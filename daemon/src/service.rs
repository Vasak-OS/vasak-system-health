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

use crate::sources::{CrashSource, FailedUnitsSource, JournalCrashSource, SystemdUnitsSource};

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
    async fn failed_units(&self) -> Vec<FailedUnit> {
        let units = Arc::clone(&self.units);
        tokio::task::spawn_blocking(move || units.failed_units())
            .await
            .unwrap_or_default()
    }

    /// Los crashes más recientes, a lo sumo `max`.
    async fn recent_crashes(&self, max: u32) -> Vec<Crash> {
        let crashes = Arc::clone(&self.crashes);
        tokio::task::spawn_blocking(move || crashes.recent_crashes(max))
            .await
            .unwrap_or_default()
    }

    /// Un resumen barato: `(unidades fallidas, crashes recientes)`.
    async fn summary(&self) -> (u32, u32) {
        let units = Arc::clone(&self.units);
        let crashes = Arc::clone(&self.crashes);
        tokio::task::spawn_blocking(move || {
            let failed = units.failed_units().len() as u32;
            let recent = crashes.recent_crashes(RECENT_CRASHES_FOR_SUMMARY).len() as u32;
            (failed, recent)
        })
        .await
        .unwrap_or((0, 0))
    }
}
