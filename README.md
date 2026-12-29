# Vasak system health

El servicio de salud del **sistema** de VasakOS: reporta el estado de la máquina
—unidades de systemd que fallaron y crashes recientes— por D-Bus, en el **bus de
sistema**.

> **No confundir con `vasak-health-service`.** Aquel es la salud del **usuario**
> (el tiempo de pantalla por aplicación) y corre en el bus de **sesión**. Éste es
> la salud de la **PC** y corre en el bus de **sistema**: lo que mide es de la
> máquina, no de quien está sentado frente a ella.

---

## Tecnología

[![Rust](https://img.shields.io/badge/Rust-estable-orange?style=flat&logo=rust)](https://www.rust-lang.org/) [![systemd](https://img.shields.io/badge/systemd-system%20bus-24283b?style=flat&logo=systemd)](https://systemd.io/) [![D-Bus](https://img.shields.io/badge/D-Bus-system-42b883?style=flat&logo=dbus)](https://dbus.freedesktop.org/) [![zbus](https://img.shields.io/badge/zbus-5-orange?style=flat&logo=rust)](https://github.com/dbus2/zbus)

[![CI](https://github.com/Vasak-OS/vasak-system-health/actions/workflows/ci.yml/badge.svg)](https://github.com/Vasak-OS/vasak-system-health/actions/workflows/ci.yml)
[![Licencia](https://img.shields.io/github/license/Vasak-OS/vasak-system-health?style=flat)](LICENSE)

---

## Descripción

`vasak-system-health` es un demonio de Rust sin ventana. No dibuja nada: Monitor,
el escritorio y Configuración —que viven en otros repositorios— son los que
muestran los informes. Expone una interfaz D-Bus de sólo lectura sobre el bus de
sistema para responder dos preguntas sobre la salud de la máquina:

- ¿Qué unidades de systemd están en estado fallido?
- ¿Qué crashes hubo recientemente (coredumps del journal)?

Por qué un servicio aparte y no parte del escritorio o de Monitor: el estado del
manager de sistema y los coredumps viven en el bus de sistema y el journal, no en
la sesión del usuario. Un servicio dedicado concentra ese acceso en un proceso
chico y endurecido, con una política de bus acotada, en lugar de darle esos
permisos a cada aplicación que quiera mostrar el dato.

Por qué un demonio de Rust y no una aplicación de Tauri: un runtime de WebKit
residente para un servicio sin ventana es el error ya documentado para otros
demonios del sistema de VasakOS.

---

## Estado — esqueleto

Este repositorio arranca como **esqueleto que compila, corre y sirve la interfaz
D-Bus devolviendo resultados vacíos**. La lógica real de lectura (systemd +
coredumps) llega como PR #1 con sus pruebas. Los tres métodos devuelven stubs:
`FailedUnits` → `[]`, `RecentCrashes` → `[]`, `Summary` → `(0, 0)`.

---

## Interfaz D-Bus

| | |
|---|---|
| **Bus** | sistema |
| **Nombre** | `ar.net.vasak.os.SystemHealth` |
| **Ruta** | `/ar/net/vasak/os/SystemHealth` |
| **Interfaz** | `ar.net.vasak.os.SystemHealth` |

### Métodos (todos de sólo lectura)

| Método | Firma | Tipo D-Bus | Qué devuelve |
|---|---|---|---|
| `FailedUnits` | `() → Vec<FailedUnit>` | `a(ssssb)` | Las unidades del sistema en estado fallido |
| `RecentCrashes` | `(max: u32) → Vec<Crash>` | `u → a(tsss)` | A lo sumo `max` crashes recientes |
| `Summary` | `() → (u32, u32)` | `(uu)` | `(unidades fallidas, crashes recientes)`, sin traer las listas |

### Estructuras

**`FailedUnit`** — tipo D-Bus `(ssssb)`:

| Campo | Tipo | Qué es |
|---|---|---|
| `unit` | `String` | Nombre de la unidad (`nginx.service`) |
| `active_state` | `String` | `ActiveState` (normalmente `failed`) |
| `sub_state` | `String` | `SubState` (`failed`, `exited`…) |
| `result` | `String` | `Result` (`exit-code`, `signal`, `timeout`, `core-dump`…) |
| `del_usuario` | `bool` | `true` si la unidad es del manager de usuario; en v1 siempre `false` |

**`Crash`** — tipo D-Bus `(tsss)`:

| Campo | Tipo | Qué es |
|---|---|---|
| `realtime_us` | `u64` | Microsegundos desde la época (`__REALTIME_TIMESTAMP` del journal) |
| `unit_or_comm` | `String` | La unidad del crash, o el `COMM` del proceso si no hay unidad |
| `signal` | `String` | La señal que lo tumbó (`SIGSEGV`, `SIGABRT`…), o vacío |
| `exe` | `String` | Ruta del ejecutable que crasheó |

El contrato vive una sola vez en el crate `vasak-system-protocol`, que además
publica un proxy de zbus 5 (`SystemHealthProxy`) para el lado cliente.

---

## Alcance del v1

- **Unidades fallidas:** del manager de **sistema** (`org.freedesktop.systemd1`).
  Las del manager de **usuario** quedan como follow-up; el campo `del_usuario` de
  `FailedUnit` ya existe para distinguirlas sin cambiar el tipo D-Bus, y en v1 es
  siempre `false`.
- **Crashes:** coredumps del **sistema** leídos del journal.

El reporte (enviar la salud a un destino) es un flujo aparte que va siempre con
confirmación; en v1 el destino es un archivo local, y más adelante un post anónimo
al foro.

---

## Arquitectura

| Crate | Qué es |
|---|---|
| `vasak-system-protocol` | El contrato D-Bus: structs y el proxy de zbus 5. Lo consumen los clientes sin arrastrar el demonio |
| `vasak-system-daemon` | El binario `vasak-system-health`: pide el nombre en el bus de sistema y sirve la interfaz |

El demonio y el protocolo van en crates separados para que Monitor, el escritorio
y Configuración puedan depender del contrato sin arrastrar lo que el servicio
necesita para su trabajo.

---

## Packaging

Tres piezas en `packaging/`, todas del lado del **sistema**:

| Archivo | Destino | Para qué |
|---|---|---|
| `vasak-system-health.service` | `/usr/lib/systemd/system/` | La unidad de systemd de sistema (`Type=dbus`, endurecida) |
| `ar.net.vasak.os.SystemHealth.service` | `/usr/share/dbus-1/system-services/` | Activación por D-Bus del bus de sistema |
| `ar.net.vasak.os.SystemHealth.conf` | `/usr/share/dbus-1/system.d/` | La política del bus de sistema. Imprescindible: sin ella no se puede poseer el nombre |

El servicio corre como `root` y se endurece fuerte: sin red, sin capacidades, con
el filesystem de sólo lectura (`ProtectSystem=strict`, `ProtectHome=yes`), y sólo
el grupo `systemd-journal` como extra para poder leer los coredumps del journal.

---

## Desarrollo

```bash
# Compilar
cargo build

# Pruebas (con el candado al día)
cargo test --locked

# Formato y lint
cargo fmt --check
cargo clippy
```

El binario pide el nombre en el bus de sistema, así que para correrlo de verdad
hace falta la política instalada (`packaging/ar.net.vasak.os.SystemHealth.conf`);
`cargo build` y `cargo test` no corren el binario y no la necesitan.

---

## Licencia

`GPL-3.0-or-later` — Copyright © 2026 **Vasak-OS Contributors**

[Ver licencia completa](LICENSE)
