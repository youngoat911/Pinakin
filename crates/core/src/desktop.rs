//! The desktop session that captures go through (D113).
//!
//! On Linux this is the D-Bus session bus, where the desktop portal and the
//! notification server live. On Windows there is nothing to connect to: a
//! program can read the screen of the session it runs in (D126). Other
//! systems have no capture backend yet, so [`Desktop::connect`] fails there
//! with [`unsupported_platform`](crate::Error::Unsupported), and every capture
//! fails with it too.

#[cfg(not(windows))]
use crate::error::Error;
use crate::error::Result;

/// A connection to the user's desktop session.
#[derive(Debug, Clone)]
pub struct Desktop {
    #[cfg(target_os = "linux")]
    bus: zbus::Connection,
}

impl Desktop {
    /// Connects to the session. On Linux that is the session bus, or the bus
    /// at `address` when one is given (tests run a private one).
    pub async fn connect(address: Option<&str>) -> Result<Desktop> {
        #[cfg(target_os = "linux")]
        {
            let conn = match address {
                None => zbus::Connection::session().await,
                Some(addr) => match zbus::connection::Builder::address(addr) {
                    Ok(builder) => builder.build().await,
                    Err(e) => Err(e),
                },
            };
            conn.map(|bus| Desktop { bus }).map_err(|e| Error::NoSessionBus(e.to_string()))
        }
        #[cfg(windows)]
        {
            let _ = address;
            Ok(Desktop {})
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = address;
            Err(Error::Unsupported("capturing the screen"))
        }
    }

    /// The session bus.
    #[cfg(target_os = "linux")]
    pub fn bus(&self) -> &zbus::Connection {
        &self.bus
    }
}
