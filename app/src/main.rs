mod integrations;
mod platform;
mod terminal_ffi;
mod theme;
mod workspace;

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

use cxx_qt_lib::{QByteArray, QQmlApplicationEngine, QString, QUrl, QVector};

/// Split raw process argv around the first `-e`. Everything before `-e` goes
/// to Qt; everything after `-e` is the child command's argument vector and
/// must be valid UTF-8 so Rex's JSON API doesn't silently alter bytes.
fn split_cli_args(args: impl IntoIterator<Item = OsString>) -> Result<(Vec<OsString>, Option<Vec<String>>), String> {
    let mut iter = args.into_iter();
    let mut qt_args = Vec::new();
    if let Some(prog) = iter.next() {
        qt_args.push(prog);
    }
    while let Some(arg) = iter.next() {
        if arg == OsStr::new("-e") {
            let mut cmd = Vec::new();
            for item in iter {
                match item.into_string() {
                    Ok(s) => cmd.push(s),
                    Err(_) => return Err("little-arms: -e arguments must be valid UTF-8".into()),
                }
            }
            return Ok((qt_args, (!cmd.is_empty()).then_some(cmd)));
        }
        qt_args.push(arg);
    }
    Ok((qt_args, None))
}

fn main() {
    // An askpass prompt is untrusted plain text, never a Qt or -e argument.
    if let Some(socket) = std::env::var_os("LITTLE_ARMS_ASKPASS_SOCKET") {
        std::process::exit(if workspace::ssh::askpass(socket).is_ok() { 0 } else { 1 });
    }
    let (qt_args, exec_cmd) = match split_cli_args(std::env::args_os()) {
        Ok(parsed) => parsed,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(1);
        }
    };

    // Hyprland draws no decorations, and we draw our own chrome everywhere else.
    // SAFETY: set before Qt or any other thread starts.
    unsafe {
        std::env::set_var("QT_WAYLAND_DISABLE_WINDOWDECORATION", "1");
        // QML errors belong on stderr, not only in the journal.
        if std::env::var_os("QT_FORCE_STDERR_LOGGING").is_none() {
            std::env::set_var("QT_FORCE_STDERR_LOGGING", "1");
        }
    }

    if let Some(argv) = exec_cmd {
        let cwd = std::env::current_dir().ok().and_then(|p| p.into_os_string().into_string().ok());
        workspace::set_launch_command(argv, cwd);
    }

    let mut qargs = QVector::<QByteArray>::default();
    for arg in &qt_args {
        qargs.append(QByteArray::from(arg.as_bytes()));
    }
    let mut app = platform::new_gui_application(&qargs);
    if let Some(mut app) = app.as_mut() {
        app.as_mut().set_application_name(&QString::from("little-arms"));
        app.as_mut().set_application_version(&QString::from(env!("CARGO_PKG_VERSION")));
    }

    platform::set_desktop_file_name("little-arms");
    platform::set_window_icon("little-arms", ":/qt/qml/packaging/icons/little-arms.svg");

    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/LittleArms/qml/Main.qml"));
    }

    let code = app.as_mut().map(|app| app.exec()).unwrap_or(0);

    // The network thread feeds terminals and the notifier; stop it while
    // they're still alive. The engine and app drop after this.
    workspace::shutdown(std::time::Duration::from_secs(1));
    drop(engine);
    drop(app);
    // Qt.exit(code) from QML (a failed --screenshot) reaches the shell.
    if code != 0 {
        std::process::exit(code);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    use super::split_cli_args;

    #[test]
    fn splits_qt_and_exec_args_around_dash_e() {
        let os = |s: &[&str]| s.iter().map(OsString::from).collect::<Vec<_>>();
        let st = |s: &[&str]| s.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert_eq!(split_cli_args(os(&["little-arms"])).unwrap(), (os(&["little-arms"]), None));
        assert_eq!(
            split_cli_args(os(&["little-arms", "--screenshot=/tmp/x.png"])).unwrap(),
            (os(&["little-arms", "--screenshot=/tmp/x.png"]), None)
        );
        assert_eq!(split_cli_args(os(&["little-arms", "-e"])).unwrap(), (os(&["little-arms"]), None));
        assert_eq!(
            split_cli_args(os(&["little-arms", "-e", "/usr/bin/echo", "-platform", "bogus"])).unwrap(),
            (os(&["little-arms"]), Some(st(&["/usr/bin/echo", "-platform", "bogus"])))
        );
        assert_eq!(
            split_cli_args(os(&["little-arms", "--screenshot=/tmp/x.png", "-e", "sh", "-c", "echo -e"])).unwrap(),
            (os(&["little-arms", "--screenshot=/tmp/x.png"]), Some(st(&["sh", "-c", "echo -e"])))
        );
    }

    #[test]
    fn rejects_non_utf8_exec_args() {
        let bad = OsString::from_vec(b"file-\xff".to_vec());
        let args = vec![OsString::from("little-arms"), OsString::from("-e"), OsString::from("echo"), bad];
        assert!(split_cli_args(args).is_err());
    }
}
