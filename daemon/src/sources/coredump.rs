//! Lectura de los crashes recientes desde el journal (coredumps de
//! `systemd-coredump`). Se usa `journalctl -o json` por subprocess, a propósito:
//! así el binario no enlaza libsystemd ni agranda su `NEEDED`. El glue corre el
//! proceso; el parseo de un registro JSON a `Crash` es una función libre y pura.

use std::process::Command;

use serde_json::Value;

use vasak_system_protocol::Crash;

use super::{CrashSource, SourceError};

/// `MESSAGE_ID` con el que `systemd-coredump` marca cada coredump en el journal.
const COREDUMP_MESSAGE_ID: &str = "fc2e22bc6ee647b6b90729ab34a250b1";

/// Ruta del ejecutable de `systemd-coredump`, que journald graba en `_EXE` de
/// cada registro de coredump desde las credenciales del proceso escritor: un
/// proceso común no la puede falsear. `MESSAGE_ID`, en cambio, cualquiera lo
/// puede escribir, así que por sí solo no prueba que el registro sea un coredump
/// real. Por eso se filtra también por `_EXE`, y no por `_UID`: `_UID` lleva el
/// uid del proceso que crasheó, no el 0 del escritor, así que no sirve de prueba.
const COREDUMP_EXE: &str = "/usr/lib/systemd/systemd-coredump";

/// Fuente real: lee los coredumps del journal del sistema.
pub struct JournalCrashSource;

impl CrashSource for JournalCrashSource {
    fn recent_crashes(&self, max: u32) -> Result<Vec<Crash>, SourceError> {
        if max == 0 {
            return Ok(Vec::new());
        }
        match run_journalctl(max) {
            Ok(output) => Ok(parse_crashes(&output)),
            Err(error) => {
                eprintln!("vasak-system-health: no se pudieron leer los coredumps: {error}");
                Err(error)
            }
        }
    }
}

/// Los argumentos de `journalctl`: los `max` registros más recientes, el más
/// nuevo primero, en JSON (una línea por registro), filtrados por el
/// `MESSAGE_ID` del coredump **y** por `_EXE` de `systemd-coredump` (journalctl
/// AND-ea los matches de campos distintos). Está separado para poder probar que
/// arma los dos matches sin correr el proceso.
pub(crate) fn journalctl_args(max: u32) -> Vec<String> {
    vec![
        "--output=json".to_owned(),
        "--no-pager".to_owned(),
        "--reverse".to_owned(),
        format!("--lines={max}"),
        format!("MESSAGE_ID={COREDUMP_MESSAGE_ID}"),
        format!("_EXE={COREDUMP_EXE}"),
    ]
}

/// Corre `journalctl` con [`journalctl_args`]. Si el proceso no termina con
/// éxito, devuelve el error con el código de salida y el `stderr` capturado, en
/// vez de tragar la falla como una salida vacía.
fn run_journalctl(max: u32) -> Result<String, SourceError> {
    let output = Command::new("journalctl")
        .args(journalctl_args(max))
        .output()?;
    if !output.status.success() {
        let codigo = output
            .status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "desconocido (terminado por señal)".to_owned());
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(SourceError::new(format!(
            "journalctl salió con código {codigo}: {}",
            stderr.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Parsea la salida de `journalctl -o json` (una línea = un registro) a una lista
/// de `Crash`, descartando las líneas que no son JSON o a las que les falta el
/// timestamp. Conserva el orden de entrada (el más reciente primero).
pub(crate) fn parse_crashes(json_lines: &str) -> Vec<Crash> {
    json_lines
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| parse_crash(&record))
        .collect()
}

/// Mapea un registro JSON del journal a un `Crash`. Devuelve `None` si falta el
/// `__REALTIME_TIMESTAMP` o no es un entero: sin él el crash no se puede ubicar
/// en el tiempo.
pub(crate) fn parse_crash(record: &Value) -> Option<Crash> {
    let realtime_us = field(record, "__REALTIME_TIMESTAMP")?.parse::<u64>().ok()?;
    // La unidad a la que systemd atribuye el crash; si no hay, el `COMM` del
    // proceso, como dice el protocolo.
    let unit_or_comm = field(record, "COREDUMP_UNIT")
        .or_else(|| field(record, "_SYSTEMD_UNIT"))
        .or_else(|| field(record, "COREDUMP_COMM"))
        .or_else(|| field(record, "_COMM"))
        .unwrap_or_default()
        .to_owned();
    let signal = field(record, "COREDUMP_SIGNAL_NAME")
        .unwrap_or_default()
        .to_owned();
    let exe = field(record, "COREDUMP_EXE").unwrap_or_default().to_owned();
    Some(Crash {
        realtime_us,
        unit_or_comm,
        signal,
        exe,
    })
}

/// Un campo del registro como `&str`, o `None` si no está o no es texto (los
/// campos binarios del journal vienen como arreglo de bytes, no como string).
fn field<'a>(record: &'a Value, key: &str) -> Option<&'a str> {
    record.get(key)?.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn registro(extra: Value) -> Value {
        let mut base = json!({ "__REALTIME_TIMESTAMP": "1700000000123456" });
        for (clave, valor) in extra.as_object().unwrap() {
            base[clave] = valor.clone();
        }
        base
    }

    #[test]
    fn un_registro_completo_se_mapea_con_todos_sus_campos() {
        let record = registro(json!({
            "COREDUMP_UNIT": "app.service",
            "COREDUMP_SIGNAL_NAME": "SIGSEGV",
            "COREDUMP_EXE": "/usr/bin/app",
        }));
        assert_eq!(
            parse_crash(&record),
            Some(Crash {
                realtime_us: 1_700_000_000_123_456,
                unit_or_comm: "app.service".to_owned(),
                signal: "SIGSEGV".to_owned(),
                exe: "/usr/bin/app".to_owned(),
            })
        );
    }

    #[test]
    fn sin_timestamp_no_hay_crash() {
        let record = json!({ "COREDUMP_UNIT": "app.service" });
        assert_eq!(parse_crash(&record), None);
    }

    #[test]
    fn un_timestamp_no_numerico_no_hay_crash() {
        let record = json!({ "__REALTIME_TIMESTAMP": "ayer" });
        assert_eq!(parse_crash(&record), None);
    }

    #[test]
    fn con_solo_comm_la_unidad_es_el_comm() {
        let record = registro(json!({ "_COMM": "solo" }));
        assert_eq!(parse_crash(&record).unwrap().unit_or_comm, "solo");
    }

    #[test]
    fn coredump_comm_gana_sobre_comm() {
        let record = registro(json!({ "_COMM": "viejo", "COREDUMP_COMM": "nuevo" }));
        assert_eq!(parse_crash(&record).unwrap().unit_or_comm, "nuevo");
    }

    #[test]
    fn systemd_unit_gana_sobre_los_comm() {
        let record = registro(json!({
            "_COMM": "c1",
            "COREDUMP_COMM": "c2",
            "_SYSTEMD_UNIT": "u.service",
        }));
        assert_eq!(parse_crash(&record).unwrap().unit_or_comm, "u.service");
    }

    #[test]
    fn coredump_unit_gana_sobre_todo() {
        let record = registro(json!({
            "_COMM": "c1",
            "COREDUMP_COMM": "c2",
            "_SYSTEMD_UNIT": "otra.service",
            "COREDUMP_UNIT": "primera.service",
        }));
        assert_eq!(
            parse_crash(&record).unwrap().unit_or_comm,
            "primera.service"
        );
    }

    #[test]
    fn sin_ningun_identificador_la_unidad_queda_vacia() {
        let record = registro(json!({}));
        assert_eq!(parse_crash(&record).unwrap().unit_or_comm, "");
    }

    #[test]
    fn senal_y_exe_ausentes_quedan_vacios() {
        let crash = parse_crash(&registro(json!({ "_COMM": "x" }))).unwrap();
        assert_eq!(crash.signal, "");
        assert_eq!(crash.exe, "");
    }

    #[test]
    fn un_campo_binario_se_trata_como_ausente() {
        // El journal serializa los campos no-UTF8 como arreglo de bytes.
        let record = registro(json!({
            "COREDUMP_UNIT": [97, 98, 99],
            "COREDUMP_SIGNAL_NAME": [1, 2],
            "COREDUMP_EXE": [3],
            "_COMM": "respaldo",
        }));
        let crash = parse_crash(&record).unwrap();
        assert_eq!(crash.unit_or_comm, "respaldo");
        assert_eq!(crash.signal, "");
        assert_eq!(crash.exe, "");
    }

    #[test]
    fn varias_lineas_dan_varios_crashes_en_orden() {
        let entrada = concat!(
            r#"{"__REALTIME_TIMESTAMP":"300","_COMM":"c"}"#,
            "\n",
            r#"{"__REALTIME_TIMESTAMP":"200","_COMM":"b"}"#,
            "\n",
            r#"{"__REALTIME_TIMESTAMP":"100","_COMM":"a"}"#,
            "\n",
        );
        let crashes = parse_crashes(entrada);
        let nombres: Vec<_> = crashes.iter().map(|c| c.unit_or_comm.as_str()).collect();
        assert_eq!(nombres, ["c", "b", "a"]);
        assert_eq!(crashes[0].realtime_us, 300);
    }

    #[test]
    fn las_lineas_que_no_son_json_se_descartan() {
        let entrada = concat!(
            "-- No entries --\n",
            r#"{"__REALTIME_TIMESTAMP":"1","_COMM":"a"}"#,
            "\n",
            "basura {\n",
            r#"{"__REALTIME_TIMESTAMP":"2","_COMM":"b"}"#,
        );
        let crashes = parse_crashes(entrada);
        assert_eq!(crashes.len(), 2);
        assert_eq!(crashes[0].unit_or_comm, "a");
        assert_eq!(crashes[1].unit_or_comm, "b");
    }

    #[test]
    fn una_linea_json_sin_timestamp_se_descarta() {
        let entrada = concat!(
            r#"{"_COMM":"sin-tiempo"}"#,
            "\n",
            r#"{"__REALTIME_TIMESTAMP":"5","_COMM":"ok"}"#,
        );
        let crashes = parse_crashes(entrada);
        assert_eq!(crashes.len(), 1);
        assert_eq!(crashes[0].unit_or_comm, "ok");
    }

    #[test]
    fn una_entrada_vacia_no_da_crashes() {
        assert!(parse_crashes("").is_empty());
    }

    #[test]
    fn los_argumentos_filtran_por_message_id_y_por_exe_de_systemd_coredump() {
        let args = journalctl_args(25);
        assert!(args.contains(&"MESSAGE_ID=fc2e22bc6ee647b6b90729ab34a250b1".to_owned()));
        assert!(args.contains(&"_EXE=/usr/lib/systemd/systemd-coredump".to_owned()));
    }

    #[test]
    fn los_argumentos_piden_json_sin_pager_del_mas_nuevo_y_con_el_tope() {
        let args = journalctl_args(25);
        for esperado in ["--output=json", "--no-pager", "--reverse", "--lines=25"] {
            assert!(
                args.contains(&esperado.to_owned()),
                "falta {esperado}: {args:?}"
            );
        }
    }

    #[test]
    fn el_tope_de_lineas_sigue_al_max_pedido() {
        assert!(journalctl_args(3).contains(&"--lines=3".to_owned()));
        assert!(journalctl_args(500).contains(&"--lines=500".to_owned()));
    }

    #[test]
    fn sin_pedir_crashes_no_se_corre_journalctl_ni_falla() {
        assert_eq!(JournalCrashSource.recent_crashes(0).unwrap(), Vec::new());
    }
}
