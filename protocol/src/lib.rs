//! El contrato entre el servicio de salud del sistema y quien lo consulta
//! (Monitor, el escritorio, Configuración).
//!
//! Todo lo que viaja por D-Bus se define acá una sola vez, así los dos lados no
//! se separan: un campo renombrado en una punta deja de compilar en la otra en
//! lugar de volverse, en silencio, un informe que nunca cuadra.
//!
//! # Qué mide y a diferencia de qué
//!
//! Este es el servicio de salud del **sistema** (la PC): unidades de systemd
//! que fallaron y crashes recientes (coredumps del journal). No confundir con
//! `vasak-health-service`, que es la salud del **usuario** (tiempo de pantalla):
//! otro repositorio, otro bus. Aquel corre en el bus de **sesión**, como el
//! usuario; éste corre en el bus de **sistema**, porque lo que mide —el estado
//! de las unidades del manager de sistema y los coredumps— es de la máquina, no
//! de quien está sentado frente a ella.

use serde::{Deserialize, Serialize};
use zbus::zvariant::Type;

// ── Direcciones del bus ───────────────────────────────────────────────────────

/// El servicio corre en el bus de **sistema** y posee este nombre bien conocido.
pub const SERVICE_NAME: &str = "ar.net.vasak.os.SystemHealth";
pub const PATH: &str = "/ar/net/vasak/os/SystemHealth";
pub const INTERFACE: &str = "ar.net.vasak.os.SystemHealth";

// ── Unidades fallidas ─────────────────────────────────────────────────────────

/// Una unidad de systemd que está en estado fallido.
///
/// Tipo D-Bus: `(ssssb)`; una lista de ellas es `a(ssssb)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct FailedUnit {
    /// El nombre de la unidad, como lo da systemd (`nginx.service`, …).
    pub unit: String,
    /// `ActiveState` de la unidad (`failed`, normalmente).
    pub active_state: String,
    /// `SubState` de la unidad (`failed`, `exited`, …): el detalle dentro del
    /// estado activo.
    pub sub_state: String,
    /// `Result` de la unidad (`exit-code`, `signal`, `timeout`, `core-dump`…):
    /// por qué quedó fallida.
    pub result: String,
    /// Si la unidad es del manager de **usuario** (`true`) o del de **sistema**
    /// (`false`). En v1 siempre `false` —sólo se leen las del sistema—; el campo
    /// queda reservado para cuando se agreguen las del usuario como follow-up,
    /// sin cambiar el tipo D-Bus.
    pub del_usuario: bool,
}

// ── Crashes ────────────────────────────────────────────────────────────────────

/// Un crash registrado en el journal (coredump del sistema).
///
/// Tipo D-Bus: `(tsss)`; una lista de ellos es `a(tsss)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct Crash {
    /// Cuándo ocurrió, en microsegundos desde la época (`__REALTIME_TIMESTAMP`
    /// del journal): quien consulta formatea la fecha con su zona horaria.
    pub realtime_us: u64,
    /// La unidad a la que se le atribuye el crash, o el `COMM` del proceso si no
    /// hay unidad.
    pub unit_or_comm: String,
    /// La señal que lo tumbó (`SIGSEGV`, `SIGABRT`, …), o vacío si no se conoce.
    pub signal: String,
    /// La ruta del ejecutable que crasheó.
    pub exe: String,
}

// ── El proxy, para quien esté en zbus 5 ───────────────────────────────────────

/// El lado cliente del servicio, para quien consulte la salud del sistema.
///
/// Lo usa quien esté en la misma versión de zbus que el servicio; quien esté en
/// zbus 4 replica estas firmas a mano, como hacen otros repos del ecosistema.
#[zbus::proxy(
    interface = "ar.net.vasak.os.SystemHealth",
    default_service = "ar.net.vasak.os.SystemHealth",
    default_path = "/ar/net/vasak/os/SystemHealth",
    gen_blocking = false
)]
pub trait SystemHealth {
    /// Las unidades del sistema que están en estado fallido.
    fn failed_units(&self) -> zbus::Result<Vec<FailedUnit>>;

    /// Los crashes más recientes, a lo sumo `max`.
    fn recent_crashes(&self, max: u32) -> zbus::Result<Vec<Crash>>;

    /// Un resumen barato: `(cantidad de unidades fallidas, cantidad de crashes
    /// recientes)`, para quien sólo quiere el número sin traer las listas.
    fn summary(&self) -> zbus::Result<(u32, u32)>;
}
