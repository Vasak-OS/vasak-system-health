//! El servicio de salud del **sistema** de VasakOS.
//!
//! Reporta la salud de la máquina: unidades de systemd que fallaron y crashes
//! recientes (coredumps del journal). Lo consultan Monitor, el escritorio y
//! Configuración por D-Bus.
//!
//! No confundir con `vasak-health-service`, que es la salud del **usuario**
//! (tiempo de pantalla) y corre en el bus de sesión. Éste corre en el bus de
//! **sistema**, porque lo que mide es de la PC, no de quien la usa.
//!
//! No dibuja nada: otros procesos muestran los informes. Por eso es un demonio
//! de Rust y no una aplicación de Tauri —un runtime de WebKit residente para un
//! servicio sin ventana es el error ya documentado para otros demonios del
//! sistema.
//!
//! Arranca, pide el nombre en el bus de sistema y sirve la interfaz, que lee las
//! unidades fallidas de systemd y los coredumps del journal a través de sus
//! fuentes (módulo `sources`).

mod service;
mod sources;

use tokio::signal::unix::{signal, SignalKind};
use zbus::connection;

use service::SystemHealthService;
use vasak_system_protocol::{PATH, SERVICE_NAME};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Bus de **sistema**, no de sesión: ésta es la diferencia central con
    // `vasak-health-service`. Poseer el nombre requiere la política en
    // `/usr/share/dbus-1/system.d/ar.net.vasak.os.SystemHealth.conf`; sin ella el
    // bus rechaza el `own` y el servicio no arranca. El build no corre el binario,
    // así que esto no afecta a `cargo build`/`test`.
    let _connection = connection::Builder::system()?
        .name(SERVICE_NAME)?
        .serve_at(PATH, SystemHealthService::new())?
        .build()
        .await?;
    println!("servicio en {SERVICE_NAME} (bus de sistema)");

    // Queda sirviendo hasta que systemd lo pare (SIGTERM) o se interrumpa.
    let mut sigterm = signal(SignalKind::terminate())?;
    let mut sigint = signal(SignalKind::interrupt())?;
    tokio::select! {
        _ = sigterm.recv() => {}
        _ = sigint.recv() => {}
    }

    println!("saliendo");
    Ok(())
}
