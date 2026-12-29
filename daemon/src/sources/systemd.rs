//! Lectura de las unidades fallidas desde `org.freedesktop.systemd1`, por D-Bus
//! y en proceso (sin subprocess). La parte que habla con el bus es glue delgado;
//! la lógica que se prueba —elegir la interfaz del `Result` y armar el
//! `FailedUnit`— vive en funciones libres y puras, sin bus.

use zbus::blocking::Connection;
use zbus::proxy;
use zbus::zvariant::OwnedObjectPath;

use vasak_system_protocol::FailedUnit;

use super::FailedUnitsSource;

/// Una fila de `ListUnitsByPatterns`, tal como la devuelve systemd: el tipo
/// D-Bus es `(ssssssouso)`.
type UnitRecord = (
    String,          // nombre de la unidad
    String,          // descripción
    String,          // load state
    String,          // active state
    String,          // sub state
    String,          // la unidad que la sigue, si hay
    OwnedObjectPath, // objeto de la unidad
    u32,             // id del job encolado, 0 si no hay
    String,          // tipo del job
    OwnedObjectPath, // objeto del job
);

#[proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1",
    gen_async = false,
    gen_blocking = true
)]
trait Manager {
    fn list_units_by_patterns(
        &self,
        states: Vec<String>,
        patterns: Vec<String>,
    ) -> zbus::Result<Vec<UnitRecord>>;
}

/// Fuente real: lee las unidades fallidas del manager de **sistema** por D-Bus.
pub struct SystemdUnitsSource;

impl FailedUnitsSource for SystemdUnitsSource {
    fn failed_units(&self) -> Vec<FailedUnit> {
        match collect_failed_units() {
            Ok(units) => units,
            Err(error) => {
                eprintln!(
                    "vasak-system-health: no se pudieron leer las unidades fallidas: {error}"
                );
                Vec::new()
            }
        }
    }
}

/// El glue: pide a systemd las unidades en estado `failed` y, por cada una, su
/// `Result`, y delega el armado del `FailedUnit` en la función pura.
fn collect_failed_units() -> zbus::Result<Vec<FailedUnit>> {
    let connection = Connection::system()?;
    // Con `gen_async = false` el proxy bloqueante no lleva sufijo: `ManagerProxy`.
    let manager = ManagerProxy::new(&connection)?;
    // El filtro por estado lo hace systemd: sólo las que están en `failed`.
    let records = manager.list_units_by_patterns(vec!["failed".to_owned()], Vec::new())?;
    let units = records
        .into_iter()
        .map(|record| {
            let (unit, _description, _load, active_state, sub_state, _following, path, ..) = record;
            let result = read_result(&connection, &path, &unit).unwrap_or_default();
            map_failed_unit(&unit, &active_state, &sub_state, &result)
        })
        .collect();
    Ok(units)
}

/// Lee la propiedad `Result` de una unidad. `Result` no vive en una interfaz
/// común sino en la específica del tipo de unidad, así que se elige por sufijo
/// ([`result_interface`]). Devuelve `None` si el tipo no tiene `Result` o si la
/// lectura falla.
fn read_result(connection: &Connection, path: &OwnedObjectPath, unit: &str) -> Option<String> {
    let interface = result_interface(unit)?;
    let proxy = zbus::blocking::Proxy::new(
        connection,
        "org.freedesktop.systemd1",
        path.as_str(),
        interface,
    )
    .ok()?;
    proxy.get_property::<String>("Result").ok()
}

/// La interfaz de systemd que expone la propiedad `Result` para una unidad,
/// elegida por el sufijo del nombre. `None` para los tipos que no tienen
/// `Result` (`.slice`, `.target`, `.device`, …).
pub(crate) fn result_interface(unit: &str) -> Option<&'static str> {
    let (_, extension) = unit.rsplit_once('.')?;
    let interface = match extension {
        "service" => "org.freedesktop.systemd1.Service",
        "socket" => "org.freedesktop.systemd1.Socket",
        "mount" => "org.freedesktop.systemd1.Mount",
        "swap" => "org.freedesktop.systemd1.Swap",
        "automount" => "org.freedesktop.systemd1.Automount",
        "timer" => "org.freedesktop.systemd1.Timer",
        "path" => "org.freedesktop.systemd1.Path",
        "scope" => "org.freedesktop.systemd1.Scope",
        _ => return None,
    };
    Some(interface)
}

/// Arma un `FailedUnit` con los campos crudos de systemd. `del_usuario` es
/// siempre `false`: v1 sólo lee el manager de sistema (el campo queda reservado
/// para el follow-up del manager de usuario, sin cambiar el tipo D-Bus).
pub(crate) fn map_failed_unit(
    unit: &str,
    active_state: &str,
    sub_state: &str,
    result: &str,
) -> FailedUnit {
    FailedUnit {
        unit: unit.to_owned(),
        active_state: active_state.to_owned(),
        sub_state: sub_state.to_owned(),
        result: result.to_owned(),
        del_usuario: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_tipo_de_unidad_con_result_usa_su_interfaz() {
        let casos = [
            ("a.service", "org.freedesktop.systemd1.Service"),
            ("a.socket", "org.freedesktop.systemd1.Socket"),
            ("a.mount", "org.freedesktop.systemd1.Mount"),
            ("a.swap", "org.freedesktop.systemd1.Swap"),
            ("a.automount", "org.freedesktop.systemd1.Automount"),
            ("a.timer", "org.freedesktop.systemd1.Timer"),
            ("a.path", "org.freedesktop.systemd1.Path"),
            ("a.scope", "org.freedesktop.systemd1.Scope"),
        ];
        for (unit, interfaz) in casos {
            assert_eq!(result_interface(unit), Some(interfaz), "unidad {unit}");
        }
    }

    #[test]
    fn los_tipos_sin_result_no_tienen_interfaz() {
        for unit in ["user.slice", "multi-user.target", "dev-sda.device"] {
            assert_eq!(result_interface(unit), None, "unidad {unit}");
        }
    }

    #[test]
    fn un_nombre_sin_punto_no_tiene_interfaz() {
        assert_eq!(result_interface("sinextension"), None);
    }

    #[test]
    fn el_sufijo_se_toma_del_ultimo_punto() {
        assert_eq!(
            result_interface("dev-disk-by.service.mount"),
            Some("org.freedesktop.systemd1.Mount")
        );
    }

    #[test]
    fn map_failed_unit_copia_los_cuatro_campos_y_no_es_del_usuario() {
        let unit = map_failed_unit("nginx.service", "failed", "failed", "exit-code");
        assert_eq!(
            unit,
            FailedUnit {
                unit: "nginx.service".to_owned(),
                active_state: "failed".to_owned(),
                sub_state: "failed".to_owned(),
                result: "exit-code".to_owned(),
                del_usuario: false,
            }
        );
    }

    #[test]
    fn map_failed_unit_no_mezcla_estado_activo_y_subestado() {
        let unit = map_failed_unit("u.timer", "activo", "sub", "res");
        assert_eq!(unit.active_state, "activo");
        assert_eq!(unit.sub_state, "sub");
        assert_eq!(unit.result, "res");
    }
}
