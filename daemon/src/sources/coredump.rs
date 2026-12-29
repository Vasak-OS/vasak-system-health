//! Lectura de los crashes recientes desde el journal (coredumps de
//! `systemd-coredump`). Se usa `journalctl -o json` por subprocess, a propósito:
//! así el binario no enlaza libsystemd ni agranda su `NEEDED`. El glue corre el
//! proceso; el parseo de un registro JSON a `Crash` es una función libre y pura.

use std::process::Command;

use serde_json::Value;

use vasak_system_protocol::Crash;

use super::CrashSource;

/// `MESSAGE_ID` con el que `systemd-coredump` marca cada coredump en el journal.
const COREDUMP_MESSAGE_ID: &str = "fc2e22bc6ee647b6b90729ab34a250b1";

/// Fuente real: lee los coredumps del journal del sistema.
pub struct JournalCrashSource;

impl CrashSource for JournalCrashSource {
    fn recent_crashes(&self, max: u32) -> Vec<Crash> {
        if max == 0 {
            return Vec::new();
        }
        match run_journalctl(max) {
            Ok(output) => parse_crashes(&output),
            Err(error) => {
                eprintln!("vasak-system-health: no se pudieron leer los coredumps: {error}");
                Vec::new()
            }
        }
    }
}

/// Corre `journalctl` filtrando por el `MESSAGE_ID` de los coredumps y pide los
/// `max` más recientes, el más nuevo primero, en JSON (una línea por registro).
fn run_journalctl(max: u32) -> std::io::Result<String> {
    let output = Command::new("journalctl")
        .arg("--output=json")
        .arg("--no-pager")
        .arg("--reverse")
        .arg(format!("--lines={max}"))
        .arg(format!("MESSAGE_ID={COREDUMP_MESSAGE_ID}"))
        .output()?;
    if !output.status.success() {
        return Ok(String::new());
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
