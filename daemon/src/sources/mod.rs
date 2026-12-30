//! Las fuentes de datos del servicio, cada una detrás de un trait, para que el
//! servicio no dependa de D-Bus ni del journal al probarse: las pruebas inyectan
//! fakes con `SystemHealthService::with_sources`, y la lógica pura (mapeo y
//! parseo) se prueba sin bus con las funciones libres de cada submódulo.

pub(crate) mod coredump;
pub(crate) mod systemd;

pub use coredump::JournalCrashSource;
pub use systemd::SystemdUnitsSource;

use std::error::Error;
use std::fmt;

use vasak_system_protocol::{Crash, FailedUnit};

/// Error de una fuente de datos: la lectura (D-Bus, journal, subprocess) falló,
/// y eso no se puede confundir con un sistema sano. El servicio lo propaga como
/// error de D-Bus en vez de responder con una lista vacía.
#[derive(Debug)]
pub struct SourceError(String);

impl SourceError {
    /// Arma el error con un mensaje descriptivo.
    pub fn new(mensaje: impl Into<String>) -> Self {
        Self(mensaje.into())
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for SourceError {}

impl From<zbus::Error> for SourceError {
    fn from(error: zbus::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<std::io::Error> for SourceError {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

/// De dónde salen las unidades fallidas del sistema.
pub trait FailedUnitsSource: Send + Sync {
    fn failed_units(&self) -> Result<Vec<FailedUnit>, SourceError>;
}

/// De dónde salen los crashes recientes (coredumps del journal).
pub trait CrashSource: Send + Sync {
    fn recent_crashes(&self, max: u32) -> Result<Vec<Crash>, SourceError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_error_de_fuente_muestra_su_mensaje() {
        let error = SourceError::new("journalctl salió con código 1: sin permisos");
        assert_eq!(
            error.to_string(),
            "journalctl salió con código 1: sin permisos"
        );
    }

    #[test]
    fn el_error_de_io_conserva_el_mensaje_original() {
        let origen = std::io::Error::new(std::io::ErrorKind::NotFound, "no existe journalctl");
        let error = SourceError::from(origen);
        assert!(error.to_string().contains("no existe journalctl"));
    }

    #[test]
    fn el_error_de_zbus_conserva_el_mensaje_original() {
        let origen = zbus::Error::Failure("bus caído".to_owned());
        let error = SourceError::from(origen);
        assert!(error.to_string().contains("bus caído"));
    }
}
