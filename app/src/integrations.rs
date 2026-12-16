//! Settings > Integrations: Rex's skill and session hooks for coding agents,
//! through `rex skill`. The rex command does the work; we show its report.

use std::pin::Pin;
use std::process::Command;

use cxx_qt::Threading;
use cxx_qt_lib::QString;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QString, status_json, cxx_name = "statusJson")]
        #[qproperty(QString, error)]
        #[qproperty(bool, busy)]
        type Integrations = super::IntegrationsRust;

        /// Read `rex skill status --json` again.
        #[qinvokable]
        fn refresh(self: Pin<&mut Integrations>);
        /// Run `rex skill setup` or `rex skill remove`, then refresh.
        #[qinvokable]
        fn install(self: Pin<&mut Integrations>, session_naming: bool);
        #[qinvokable]
        fn uninstall(self: Pin<&mut Integrations>);
    }

    impl cxx_qt::Threading for Integrations {}
}

#[derive(Default)]
pub struct IntegrationsRust {
    status_json: QString,
    error: QString,
    busy: bool,
}

impl qobject::Integrations {
    pub fn refresh(self: Pin<&mut Self>) {
        self.run(None);
    }
    pub fn install(self: Pin<&mut Self>, session_naming: bool) {
        let naming = format!("--session-naming={session_naming}");
        self.run(Some(vec!["skill".into(), "setup".into(), naming]));
    }
    pub fn uninstall(self: Pin<&mut Self>) {
        self.run(Some(vec!["skill".into(), "remove".into()]));
    }

    fn run(mut self: Pin<&mut Self>, change: Option<Vec<String>>) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            let mut error = String::new();
            let rex = rex_client::local_rex_program();
            if let Some(args) = change {
                // Files only: never start a server just to change them.
                match Command::new(&rex).args(args).arg("--autostart=false").output() {
                    Ok(out) if !out.status.success() => error = String::from_utf8_lossy(&out.stderr).trim().to_string(),
                    Err(e) => error = format!("couldn't run rex: {e}"),
                    _ => {}
                }
            }
            let status = match Command::new(&rex).args(["skill", "status", "--json", "--autostart=false"]).output() {
                Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).to_string(),
                Ok(out) => {
                    if error.is_empty() {
                        error = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    }
                    String::new()
                }
                Err(e) => {
                    if error.is_empty() {
                        error = format!("couldn't run rex: {e}");
                    }
                    String::new()
                }
            };
            let status = QString::from(&status);
            let error = QString::from(&error);
            let _ = qt.queue(move |mut this| {
                this.as_mut().set_status_json(status);
                this.as_mut().set_error(error);
                this.set_busy(false);
            });
        });
    }
}
