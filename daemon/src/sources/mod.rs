//! Las fuentes de datos del servicio, cada una detrás de un trait, para que el
//! servicio no dependa de D-Bus ni del journal al probarse: las pruebas inyectan
//! fakes con `SystemHealthService::with_sources`, y la lógica pura (mapeo y
//! parseo) se prueba sin bus con las funciones libres de cada submódulo.

pub(crate) mod coredump;
pub(crate) mod systemd;

pub use coredump::JournalCrashSource;
pub use systemd::SystemdUnitsSource;

use vasak_system_protocol::{Crash, FailedUnit};

/// De dónde salen las unidades fallidas del sistema.
pub trait FailedUnitsSource: Send + Sync {
    fn failed_units(&self) -> Vec<FailedUnit>;
}

/// De dónde salen los crashes recientes (coredumps del journal).
pub trait CrashSource: Send + Sync {
    fn recent_crashes(&self, max: u32) -> Vec<Crash>;
}
