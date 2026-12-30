//! La interfaz D-Bus: lo que Monitor, el escritorio o Configuración pueden
//! pedirle al servicio de salud del sistema.
//!
//! Los nombres de los métodos en el bus son los mismos de Rust en PascalCase
//! (`failed_units` → `FailedUnits`), y están declarados una sola vez, igual, en
//! el proxy del crate `vasak-system-protocol`.
//!
//! El servicio no habla con systemd ni con el journal directamente: lo hace a
//! través de dos fuentes ([`FailedUnitsSource`], [`CrashSource`]), que en
//! producción se cablean con [`SystemHealthService::new`] y en las pruebas se
//! reemplazan por fakes con [`SystemHealthService::with_sources`]. Las fuentes
//! bloquean (D-Bus, subprocess), así que cada método las corre en
//! `spawn_blocking` para no trabar el runtime de Tokio.

use std::sync::Arc;

use zbus::interface;

use vasak_system_protocol::{Crash, FailedUnit};

use crate::sources::{
    CrashSource, FailedUnitsSource, JournalCrashSource, SourceError, SystemdUnitsSource,
};

/// Una falla de lectura de una fuente ([`SourceError`]) como error de D-Bus: el
/// cliente ve un error explícito, no una lista vacía que simula salud.
fn source_error(error: SourceError) -> zbus::fdo::Error {
    zbus::fdo::Error::Failed(error.to_string())
}

/// Una falla de `spawn_blocking` (la tarea entró en pánico o fue cancelada) como
/// error de D-Bus, nunca un default silencioso.
fn join_error(error: tokio::task::JoinError) -> zbus::fdo::Error {
    zbus::fdo::Error::Failed(format!("la tarea de lectura no terminó: {error}"))
}

/// Cuántos crashes se cuentan para el resumen barato. Es un tope fijo: `Summary`
/// sólo da un número para un indicador, no la lista, así que no hace falta
/// recorrer el journal entero.
const RECENT_CRASHES_FOR_SUMMARY: u32 = 50;

pub struct SystemHealthService {
    units: Arc<dyn FailedUnitsSource>,
    crashes: Arc<dyn CrashSource>,
}

impl SystemHealthService {
    /// Cablea las fuentes reales (systemd + journal del sistema).
    pub fn new() -> Self {
        Self::with_sources(Arc::new(SystemdUnitsSource), Arc::new(JournalCrashSource))
    }

    /// Construye el servicio con fuentes arbitrarias. Es el punto por el que las
    /// pruebas inyectan fakes sin tocar el bus ni el journal.
    pub fn with_sources(units: Arc<dyn FailedUnitsSource>, crashes: Arc<dyn CrashSource>) -> Self {
        Self { units, crashes }
    }
}

impl Default for SystemHealthService {
    fn default() -> Self {
        Self::new()
    }
}

#[interface(name = "ar.net.vasak.os.SystemHealth")]
impl SystemHealthService {
    /// Las unidades del sistema que están en estado fallido.
    async fn failed_units(&self) -> zbus::fdo::Result<Vec<FailedUnit>> {
        let units = Arc::clone(&self.units);
        tokio::task::spawn_blocking(move || units.failed_units())
            .await
            .map_err(join_error)?
            .map_err(source_error)
    }

    /// Los crashes más recientes, a lo sumo `max`.
    async fn recent_crashes(&self, max: u32) -> zbus::fdo::Result<Vec<Crash>> {
        let crashes = Arc::clone(&self.crashes);
        tokio::task::spawn_blocking(move || crashes.recent_crashes(max))
            .await
            .map_err(join_error)?
            .map_err(source_error)
    }

    /// Un resumen barato: `(unidades fallidas, crashes recientes)`. Si cualquiera
    /// de las dos fuentes falla, devuelve el error en vez de `(0, 0)`.
    async fn summary(&self) -> zbus::fdo::Result<(u32, u32)> {
        let units = Arc::clone(&self.units);
        let crashes = Arc::clone(&self.crashes);
        tokio::task::spawn_blocking(move || {
            let failed = units.failed_units()?.len() as u32;
            let recent = crashes.recent_crashes(RECENT_CRASHES_FOR_SUMMARY)?.len() as u32;
            Ok::<_, SourceError>((failed, recent))
        })
        .await
        .map_err(join_error)?
        .map_err(source_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FakeUnits(Vec<FailedUnit>);

    impl FailedUnitsSource for FakeUnits {
        fn failed_units(&self) -> Result<Vec<FailedUnit>, SourceError> {
            Ok(self.0.clone())
        }
    }

    /// Devuelve los crashes de siempre y registra con qué `max` lo llamaron.
    struct FakeCrashes {
        crashes: Vec<Crash>,
        llamadas: Mutex<Vec<u32>>,
    }

    impl CrashSource for FakeCrashes {
        fn recent_crashes(&self, max: u32) -> Result<Vec<Crash>, SourceError> {
            self.llamadas.lock().unwrap().push(max);
            Ok(self.crashes.clone())
        }
    }

    fn unidad(nombre: &str) -> FailedUnit {
        FailedUnit {
            unit: nombre.to_owned(),
            active_state: "failed".to_owned(),
            sub_state: "failed".to_owned(),
            result: "exit-code".to_owned(),
            del_usuario: false,
        }
    }

    fn crash(n: u64) -> Crash {
        Crash {
            realtime_us: n,
            unit_or_comm: format!("app{n}"),
            signal: "SIGSEGV".to_owned(),
            exe: "/usr/bin/app".to_owned(),
        }
    }

    fn servicio(
        units: Vec<FailedUnit>,
        crashes: Vec<Crash>,
    ) -> (SystemHealthService, Arc<FakeCrashes>) {
        let fake = Arc::new(FakeCrashes {
            crashes,
            llamadas: Mutex::new(Vec::new()),
        });
        let service = SystemHealthService::with_sources(Arc::new(FakeUnits(units)), fake.clone());
        (service, fake)
    }

    #[tokio::test]
    async fn failed_units_devuelve_lo_que_da_la_fuente() {
        let esperadas = vec![unidad("a.service"), unidad("b.timer")];
        let (service, _) = servicio(esperadas.clone(), vec![]);
        assert_eq!(service.failed_units().await.unwrap(), esperadas);
    }

    #[tokio::test]
    async fn recent_crashes_pasa_el_max_tal_cual_y_devuelve_el_resultado() {
        let esperados = vec![crash(2), crash(1)];
        let (service, fake) = servicio(vec![], esperados.clone());
        assert_eq!(service.recent_crashes(7).await.unwrap(), esperados);
        assert_eq!(*fake.llamadas.lock().unwrap(), vec![7]);
    }

    #[tokio::test]
    async fn summary_cuenta_unidades_y_crashes() {
        let (service, _) = servicio(
            vec![
                unidad("a.service"),
                unidad("b.service"),
                unidad("c.service"),
            ],
            vec![crash(1), crash(2)],
        );
        assert_eq!(service.summary().await.unwrap(), (3, 2));
    }

    #[tokio::test]
    async fn summary_sin_nada_es_cero_cero() {
        let (service, _) = servicio(vec![], vec![]);
        assert_eq!(service.summary().await.unwrap(), (0, 0));
    }

    #[tokio::test]
    async fn summary_pide_a_la_fuente_de_crashes_el_tope_de_50() {
        let (service, fake) = servicio(vec![], vec![crash(1)]);
        service.summary().await.unwrap();
        assert_eq!(*fake.llamadas.lock().unwrap(), vec![50]);
    }

    /// Fuente de unidades que siempre falla con un mensaje reconocible.
    struct UnitsRota;

    impl FailedUnitsSource for UnitsRota {
        fn failed_units(&self) -> Result<Vec<FailedUnit>, SourceError> {
            Err(SourceError::new("systemd no responde"))
        }
    }

    /// Fuente de crashes que siempre falla con un mensaje reconocible.
    struct CrashesRota;

    impl CrashSource for CrashesRota {
        fn recent_crashes(&self, _max: u32) -> Result<Vec<Crash>, SourceError> {
            Err(SourceError::new("journalctl falló"))
        }
    }

    /// Fuentes que entran en pánico: `spawn_blocking` termina en `JoinError`.
    struct UnitsPanico;

    impl FailedUnitsSource for UnitsPanico {
        fn failed_units(&self) -> Result<Vec<FailedUnit>, SourceError> {
            panic!("pánico simulado en la fuente de unidades");
        }
    }

    struct CrashesPanico;

    impl CrashSource for CrashesPanico {
        fn recent_crashes(&self, _max: u32) -> Result<Vec<Crash>, SourceError> {
            panic!("pánico simulado en la fuente de crashes");
        }
    }

    fn con(
        units: Arc<dyn FailedUnitsSource>,
        crashes: Arc<dyn CrashSource>,
    ) -> SystemHealthService {
        SystemHealthService::with_sources(units, crashes)
    }

    fn sana_units() -> Arc<dyn FailedUnitsSource> {
        Arc::new(FakeUnits(vec![]))
    }

    fn sana_crashes() -> Arc<dyn CrashSource> {
        Arc::new(FakeCrashes {
            crashes: vec![],
            llamadas: Mutex::new(Vec::new()),
        })
    }

    fn mensaje(error: zbus::fdo::Error) -> String {
        match error {
            zbus::fdo::Error::Failed(texto) => texto,
            otro => panic!("se esperaba Failed, llegó {otro:?}"),
        }
    }

    #[tokio::test]
    async fn failed_units_propaga_el_error_de_la_fuente_con_su_mensaje() {
        let service = con(Arc::new(UnitsRota), sana_crashes());
        let error = service.failed_units().await.unwrap_err();
        assert_eq!(mensaje(error), "systemd no responde");
    }

    #[tokio::test]
    async fn recent_crashes_propaga_el_error_de_la_fuente_con_su_mensaje() {
        let service = con(sana_units(), Arc::new(CrashesRota));
        let error = service.recent_crashes(10).await.unwrap_err();
        assert_eq!(mensaje(error), "journalctl falló");
    }

    #[tokio::test]
    async fn summary_falla_si_fallan_las_unidades_en_vez_de_dar_cero_cero() {
        let service = con(Arc::new(UnitsRota), sana_crashes());
        let error = service.summary().await.unwrap_err();
        assert_eq!(mensaje(error), "systemd no responde");
    }

    #[tokio::test]
    async fn summary_falla_si_fallan_los_crashes_en_vez_de_dar_cero_cero() {
        let service = con(sana_units(), Arc::new(CrashesRota));
        let error = service.summary().await.unwrap_err();
        assert_eq!(mensaje(error), "journalctl falló");
    }

    #[tokio::test]
    async fn failed_units_da_error_si_la_tarea_entra_en_panico() {
        let service = con(Arc::new(UnitsPanico), sana_crashes());
        let texto = mensaje(service.failed_units().await.unwrap_err());
        assert!(texto.contains("la tarea de lectura no terminó"), "{texto}");
    }

    #[tokio::test]
    async fn recent_crashes_da_error_si_la_tarea_entra_en_panico() {
        let service = con(sana_units(), Arc::new(CrashesPanico));
        let texto = mensaje(service.recent_crashes(5).await.unwrap_err());
        assert!(texto.contains("la tarea de lectura no terminó"), "{texto}");
    }

    #[tokio::test]
    async fn summary_da_error_si_la_tarea_entra_en_panico() {
        let service = con(Arc::new(UnitsPanico), sana_crashes());
        let texto = mensaje(service.summary().await.unwrap_err());
        assert!(texto.contains("la tarea de lectura no terminó"), "{texto}");
    }
}
