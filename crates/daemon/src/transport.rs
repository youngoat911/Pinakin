//! The channel between clients and the daemon (D113).
//!
//! On Unix it is a socket, mode 0600 in the private runtime folder. On
//! Windows it is a named pipe whose name comes from the runtime folder. The
//! pipe takes local clients only, and its default permissions let other
//! users open it for reading but not send a request. Another user can create
//! a pipe of that name before the daemon does, so a client gets the pipe only
//! once it has checked that its own user serves it (D146).

use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod imp {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    use tokio::net::{UnixListener, UnixStream};

    use crate::client::ClientError;

    pub type ServerStream = UnixStream;
    pub type ClientStream = UnixStream;

    pub struct Listener {
        inner: UnixListener,
        path: PathBuf,
    }

    /// Binds the socket at `path`. The caller holds the daemon lock, so a
    /// socket file left there is stale, and is replaced.
    pub fn bind(path: &Path) -> Result<Listener, (&'static str, io::Error)> {
        match fs::remove_file(path) {
            Ok(()) => tracing::info!("removed stale socket"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(("removing", e)),
        }
        let inner = UnixListener::bind(path).map_err(|e| ("binding", e))?;
        pinakin_core::private::secure_file(path).map_err(|e| ("securing", e))?;
        Ok(Listener { inner, path: path.to_owned() })
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<ServerStream> {
            self.inner.accept().await.map(|(stream, _)| stream)
        }

        /// Stops listening and removes the socket file.
        pub fn close(self) {
            drop(self.inner);
            let _ = fs::remove_file(&self.path);
        }
    }

    pub async fn connect(path: &Path) -> Result<ClientStream, ClientError> {
        Ok(UnixStream::connect(path).await?)
    }

    pub fn address(runtime_dir: &Path) -> PathBuf {
        runtime_dir.join("daemon.sock")
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::{Path, PathBuf};
    use std::ptr;
    use std::time::{Duration, Instant};

    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};
    use windows_sys::Win32::Security::{
        EqualSid, GetTokenInformation, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use crate::client::ClientError;

    pub type ServerStream = NamedPipeServer;
    pub type ClientStream = NamedPipeClient;

    /// Win32 `ERROR_PIPE_BUSY`: every instance of the pipe is taken.
    const ERROR_PIPE_BUSY: i32 = 231;
    /// The daemon opens a new instance right after each client connects, so
    /// a busy pipe frees up quickly.
    const BUSY_WAIT: Duration = Duration::from_secs(2);
    const BUSY_RETRY: Duration = Duration::from_millis(20);

    pub struct Listener {
        name: PathBuf,
        /// The instance the next client connects to.
        next: NamedPipeServer,
    }

    fn instance(name: &Path, first: bool) -> io::Result<NamedPipeServer> {
        ServerOptions::new().first_pipe_instance(first).reject_remote_clients(true).create(name)
    }

    /// Creates the pipe. As the first instance, this fails if any other
    /// process already serves this name.
    pub fn bind(name: &Path) -> Result<Listener, (&'static str, io::Error)> {
        let next = instance(name, true).map_err(|e| ("creating", e))?;
        Ok(Listener { name: name.to_owned(), next })
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<ServerStream> {
            let connected = self.next.connect().await;
            // A fresh instance waits for the next client, whether or not
            // this one connected.
            let fresh = instance(&self.name, false)?;
            let current = std::mem::replace(&mut self.next, fresh);
            connected.map(|()| current)
        }

        /// Stops listening. A pipe goes away with its last instance.
        pub fn close(self) {}
    }

    /// Opens the pipe, and returns it only if this user serves it.
    pub async fn connect(name: &Path) -> Result<ClientStream, ClientError> {
        let deadline = Instant::now() + BUSY_WAIT;
        let pipe = loop {
            match ClientOptions::new().open(name) {
                Ok(pipe) => break pipe,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline => {
                    tokio::time::sleep(BUSY_RETRY).await;
                }
                // The daemon lets its own user in, unless it is elevated.
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    let who = "another user, or a daemon started as administrator, has the daemon's pipe";
                    return Err(untrusted(who, e));
                }
                Err(e) => return Err(e.into()),
            }
        };
        let me = user_of(std::process::id())
            .map_err(|e| untrusted("Pinakin could not look up its own user to check the daemon's pipe", e))?;
        check_server(&pipe, &me)?;
        Ok(pipe)
    }

    /// Fails unless the process that serves `pipe` runs as `me`. A step that
    /// fails counts as untrusted too. The pid can't have gone to another
    /// process: the pipe holds on to the one that created it (D146).
    pub fn check_server(pipe: &NamedPipeClient, me: &UserSid) -> Result<(), ClientError> {
        let mut pid = 0;
        // SAFETY: the pipe is open, and `pid` takes the answer.
        win32(unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) })
            .map_err(|e| untrusted("Windows could not say which process serves the daemon's pipe", e))?;
        let who = format!("process {pid} serves the daemon's pipe");
        let server =
            user_of(pid).map_err(|e| untrusted(&format!("{who}, and its user could not be checked"), e))?;
        // SAFETY: Windows filled in both, so both point to valid SIDs.
        if unsafe { EqualSid(server.head.User.Sid, me.head.User.Sid) } == 0 {
            return Err(ClientError::Untrusted(format!("{who}, but it runs as another user")));
        }
        Ok(())
    }

    fn untrusted(what: &str, e: io::Error) -> ClientError {
        ClientError::Untrusted(format!("{what} ({e})"))
    }

    /// The user of a process, as `GetTokenInformation` writes it: `head`
    /// points to the SID in `_sid`. Always boxed, so that the pointer stays
    /// right when this moves.
    #[repr(C)]
    pub struct UserSid {
        head: TOKEN_USER,
        pub _sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }

    /// The user that process `pid` runs as.
    pub fn user_of(pid: u32) -> io::Result<Box<UserSid>> {
        // SAFETY: takes no pointers; a failure gives null, checked below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle was just opened, and nothing else closes it.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };

        let mut token = ptr::null_mut();
        // SAFETY: the process is open, and `token` takes the new handle.
        win32(unsafe { OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut token) })?;
        // SAFETY: the handle was just opened, and nothing else closes it.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };

        let mut user =
            Box::new(UserSid { head: TOKEN_USER::default(), _sid: [0; SECURITY_MAX_SID_SIZE as usize] });
        let mut written = 0;
        // SAFETY: the token is open, and Windows writes at most the size of
        // `user`, which has room for the longest SID.
        win32(unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                (&raw mut *user).cast(),
                size_of::<UserSid>() as u32,
                &mut written,
            )
        })?;
        Ok(user)
    }

    /// The result of a Win32 call that returns zero when it fails.
    fn win32(result: i32) -> io::Result<()> {
        if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    /// `\\.\pipe\pinakin-` and a hash of the runtime folder: pipe names are
    /// global, and the folder is in the user's profile, so each user, and
    /// each test, gets its own pipe.
    pub fn address(runtime_dir: &Path) -> PathBuf {
        PathBuf::from(format!(
            r"\\.\pipe\pinakin-{:016x}",
            super::fnv1a(runtime_dir.as_os_str().as_encoded_bytes())
        ))
    }
}

pub(crate) use imp::{ClientStream, Listener, ServerStream, bind, connect};

/// Where clients reach the daemon of `runtime_dir`.
pub(crate) fn address(runtime_dir: &Path) -> PathBuf {
    imp::address(runtime_dir)
}

/// Whether a failed connect means no daemon is there.
pub(crate) fn is_not_running(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused | io::ErrorKind::NotADirectory
    )
}

/// Whether a failed write means that the other end is gone, as when the
/// daemon is just stopping.
pub(crate) fn is_gone(e: &io::Error) -> bool {
    // Windows has three errors for this. Rust has a kind for two of them,
    // `ERROR_BROKEN_PIPE` and `ERROR_NO_DATA` ("the pipe is being closed"),
    // but not for `ERROR_PIPE_NOT_CONNECTED`.
    const NOT_CONNECTED: i32 = 233;
    e.kind() == io::ErrorKind::BrokenPipe || (cfg!(windows) && e.raw_os_error() == Some(NOT_CONNECTED))
}

/// 64-bit FNV-1a. Unlike std's hasher it is the same in every build, so the
/// CLI and the app, built apart, name the same pipe.
#[cfg_attr(not(windows), allow(dead_code))]
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_matches_the_reference_values() {
        // From the FNV reference test suite.
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn each_runtime_folder_has_its_own_address() {
        let a = address(Path::new("/run/user/1000/pinakin"));
        let b = address(Path::new("/run/user/1001/pinakin"));
        assert_ne!(a, b);
        assert_eq!(a, address(Path::new("/run/user/1000/pinakin")));
    }

    #[cfg(unix)]
    #[test]
    fn the_unix_address_is_the_socket_in_the_folder() {
        assert_eq!(
            address(Path::new("/run/user/1000/pinakin")),
            PathBuf::from("/run/user/1000/pinakin/daemon.sock")
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_address_is_a_local_pipe() {
        let name = address(Path::new(r"C:\Users\u\AppData\Local\pinakin\run"));
        let name = name.to_str().unwrap();
        assert!(name.starts_with(r"\\.\pipe\pinakin-"), "{name}");
        assert_eq!(name.len(), r"\\.\pipe\pinakin-".len() + 16);
    }

    #[cfg(windows)]
    #[test]
    fn a_pipe_without_a_server_is_gone() {
        for (code, gone) in [(109, true), (232, true), (233, true), (5, false), (231, false)] {
            assert_eq!(is_gone(&io::Error::from_raw_os_error(code)), gone, "{code}");
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn only_a_server_of_the_same_user_is_trusted() {
        let tmp = tempfile::tempdir().unwrap();
        let name = address(tmp.path());
        let _listener = bind(&name).unwrap();
        let pipe = connect(&name).await.unwrap();

        // This process serves the pipe. One changed bit in the SID makes the
        // client someone else.
        let mut other = imp::user_of(std::process::id()).unwrap();
        other._sid[8] ^= 1;
        let refused = imp::check_server(&pipe, &other).unwrap_err();
        assert!(refused.to_string().contains("runs as another user"), "{refused}");
    }
}
