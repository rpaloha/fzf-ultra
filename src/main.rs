mod cli;
mod daemon;
mod fuzzy;

use std::env;
use std::fs;
use std::io::{self, BufRead, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

fn current_uid() -> io::Result<u32> {
    Ok(fs::metadata("/proc/self")?.uid())
}

fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    let mut credential = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the descriptor is a valid socket and the buffer matches `length`.
    let status = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut credential as *mut libc::ucred as *mut libc::c_void,
            &mut length,
        )
    };
    if status == -1 {
        return Err(io::Error::last_os_error());
    }
    if length as usize != std::mem::size_of::<libc::ucred>() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "nieprawidłowe poświadczenia gniazda",
        ));
    }
    Ok(credential.uid)
}

fn trusted_runtime(dir: &Path) -> bool {
    let (Ok(metadata), Ok(uid)) = (fs::symlink_metadata(dir), current_uid()) else {
        return false;
    };
    metadata.is_dir() && metadata.uid() == uid && metadata.mode() & 0o077 == 0
}

fn private_dir() -> io::Result<PathBuf> {
    let uid = current_uid()?;
    let dir = env::temp_dir().join(format!("fzf-ultra-{uid}"));
    match fs::create_dir(&dir) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let metadata = fs::symlink_metadata(&dir)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "katalog socketu nie jest bezpiecznym katalogiem",
        ));
    }
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    let metadata = fs::metadata(&dir)?;
    if metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "katalog socketu ma niebezpieczne uprawnienia",
        ));
    }
    Ok(dir)
}

fn socket_dir() -> io::Result<PathBuf> {
    if let Some(dir) = env::var_os("XDG_RUNTIME_DIR") {
        let dir = PathBuf::from(dir);
        if dir.is_absolute() && trusted_runtime(&dir) {
            return Ok(dir);
        }
    }
    private_dir()
}

fn socket_path() -> io::Result<PathBuf> {
    Ok(socket_dir()?.join("fzf-ultra.sock"))
}

fn connect() -> io::Result<UnixStream> {
    let path = socket_path()?;
    let uid = current_uid()?;
    for attempt in 0..60 {
        if let Ok(stream) = UnixStream::connect(&path) {
            if peer_uid(&stream)? != uid {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "socket należy do innego użytkownika",
                ));
            }
            return Ok(stream);
        }
        if attempt == 0 {
            let exe = env::current_exe()?;
            Command::new(exe)
                .arg("daemon")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "daemon nie uruchomił się w ciągu 1,5 s",
    ))
}

fn run_menu(placeholder: &str) -> io::Result<bool> {
    let items = io::read_to_string(io::stdin().lock())?;
    let mut stream = connect()?;
    writeln!(stream, "dmenu")?;
    writeln!(stream, "{}", placeholder.replace(['\r', '\n'], " "))?;
    stream.write_all(items.as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    let mut selection = String::new();
    let received = io::BufReader::new(stream).read_line(&mut selection)?;
    if received > 0 {
        print!("{selection}");
    }
    Ok(received > 0)
}

fn main() {
    let mut args = env::args().skip(1);
    let first = args.next().unwrap_or_else(|| "toggle".to_string());
    match first.as_str() {
        "--help" | "-h" => cli::usage(),
        "--version" | "-V" => println!("fzf-ultra {}", env!("CARGO_PKG_VERSION")),
        "daemon" => {
            let result = socket_path().and_then(daemon::run);
            if let Err(error) = result {
                eprintln!("fzf-ultra daemon: {error}");
                std::process::exit(1);
            }
        }
        "--filter" | "filter" => {
            let Some(query) = args.next() else {
                eprintln!("fzf-ultra: --filter wymaga zapytania");
                std::process::exit(2);
            };
            let no_sort = args.any(|arg| arg == "--no-sort");
            cli::run_filter(&query, no_sort);
        }
        "dmenu" | "--dmenu" => {
            let placeholder = match (args.next().as_deref(), args.next()) {
                (None, None) => "Szukaj…".to_owned(),
                (Some("--placeholder"), Some(text)) if args.next().is_none() => text,
                _ => {
                    eprintln!("fzf-ultra: użyj --dmenu [--placeholder TEKST]");
                    std::process::exit(2);
                }
            };
            match run_menu(&placeholder) {
                Ok(true) => {}
                Ok(false) => std::process::exit(1),
                Err(error) => {
                    eprintln!("fzf-ultra: {error}");
                    std::process::exit(2);
                }
            }
        }
        "toggle" | "show" | "hide" => {
            if let Err(error) = connect().and_then(|mut stream| writeln!(stream, "{first}")) {
                eprintln!("fzf-ultra: {error}");
                std::process::exit(1);
            }
        }
        unknown => {
            eprintln!("fzf-ultra: nieznana komenda: {unknown}; użyj --help");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_socket_dir_is_owner_only() {
        let dir = private_dir().unwrap();
        let metadata = fs::metadata(&dir).unwrap();
        assert!(metadata.is_dir());
        assert_eq!(metadata.uid(), current_uid().unwrap());
        assert_eq!(metadata.mode() & 0o077, 0);
        assert!(trusted_runtime(&dir));
    }

    #[test]
    fn peer_credentials_report_current_user() {
        let (local, _remote) = UnixStream::pair().unwrap();
        assert_eq!(peer_uid(&local).unwrap(), current_uid().unwrap());
    }
}
