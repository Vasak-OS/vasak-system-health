//! La interfaz D-Bus: lo que Monitor, el escritorio o Configuración pueden
//! pedirle al servicio de salud del sistema.
//!
//! Los nombres de los métodos en el bus son los mismos de Rust en PascalCase
//! (`failed_units` → `FailedUnits`), y están declarados una sola vez, igual, en
//! el proxy del crate `vasak-system-protocol`.
//!
//! Esqueleto: los tres métodos devuelven stubs vacíos. La lógica real de lectura
//! (systemd + coredumps del journal) llega como PR #1 con sus pruebas.

use zbus::interface;

use vasak_system_protocol::{Crash, FailedUnit};

pub struct SystemHealthService;

#[interface(name = "ar.net.vasak.os.SystemHealth")]
impl SystemHealthService {
    /// Las unidades del sistema que están en estado fallido.
    fn failed_units(&self) -> Vec<FailedUnit> {
        // PR #1: leer de org.freedesktop.systemd1 (ListUnitsByPatterns /
        // ListUnits, filtrando ActiveState == "failed") y mapear a FailedUnit
        // con del_usuario = false (sólo el manager de sistema en v1).
        Vec::new()
    }

    /// Los crashes más recientes, a lo sumo `max`.
    fn recent_crashes(&self, max: u32) -> Vec<Crash> {
        // PR #1: leer coredumps del journal (systemd-coredump: MESSAGE_ID
        // fc2e22bc6ee647b6b90729ab34a250b1), tomando los `max` más recientes.
        let _ = max;
        Vec::new()
    }

    /// Un resumen barato: `(unidades fallidas, crashes recientes)`.
    fn summary(&self) -> (u32, u32) {
        // PR #1: contar sin materializar las listas completas.
        (0, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_esqueleto_no_reporta_unidades_fallidas() {
        assert!(SystemHealthService.failed_units().is_empty());
    }

    #[test]
    fn el_esqueleto_no_reporta_crashes() {
        assert!(SystemHealthService.recent_crashes(10).is_empty());
    }

    #[test]
    fn el_resumen_del_esqueleto_es_cero_cero() {
        assert_eq!(SystemHealthService.summary(), (0, 0));
    }
}
