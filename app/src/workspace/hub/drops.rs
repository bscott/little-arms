//! A desktop drop belongs to the pane and connection under the pointer.
//! Never resolve the target via the currently focused pane after an await.

mod archive;

use std::path::Path;
use std::sync::Arc;

use cxx_qt_lib::QString;
use rex_client::{Control, Endpoint};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use super::{HostMsg, Hub, PasteTarget, TARGET_LOST, image_view_matches, pinned_slot};

pub(super) struct Batch {
    id: u64,
    target: Arc<PasteTarget>,
    items: Vec<Item>,
    task: AbortHandle,
}

impl Drop for Batch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Item {
    name: String,
    progress: i32,
    cancel: Option<oneshot::Sender<()>>,
}

impl Hub {
    fn drop_notice(&self, message: &str) {
        let text = QString::from(message);
        let _ = self.qt.queue(move |ws| ws.drop_notice(text));
    }

    fn publish_drops(&self) {
        let mut rows = Vec::new();
        for batch in &self.drops {
            let t = &batch.target;
            for (index, item) in batch.items.iter().enumerate() {
                if item.cancel.is_some() {
                    rows.push(json!({
                        "host": t.host, "session": t.session, "block": t.block, "connection": t.connection,
                        "id": format!("{}:{index}", batch.id), "name": item.name, "percent": item.progress
                    }));
                }
            }
        }
        let rows = QString::from(&Value::Array(rows).to_string());
        let _ = self.qt.queue(move |ws| ws.set_drops_json(rows));
    }

    pub(super) fn invalidate_drops(&mut self) {
        let old = self.drops.len();
        self.drops.retain(|batch| {
            let t = &batch.target;
            pinned_slot(&self.slots, &t.host, &t.session, &t.block, &t.connection)
                .and_then(|s| s.control.as_ref()).is_some_and(|c| !c.is_closed())
        });
        if self.drops.len() != old {
            self.publish_drops();
            self.drop_notice("Transfer interrupted. Check the original folder before retrying.");
        }
    }

    pub(super) fn cancel_drop(&mut self, id: &str) {
        for batch in &mut self.drops {
            for (i, item) in batch.items.iter_mut().enumerate() {
                if format!("{}:{i}", batch.id) == id && item.progress < 100 {
                    item.cancel.take();
                    self.publish_drops();
                    return;
                }
            }
        }
    }

    pub(super) fn drop_progress(&mut self, id: u64, index: usize, percent: i32) {
        if let Some(batch) = self.drops.iter_mut().find(|batch| batch.id == id) {
            batch.items[index].progress = percent;
            self.publish_drops();
        }
    }

    pub(super) fn drop_finished(&mut self, id: u64, result: Result<(), String>) {
        if let Some(i) = self.drops.iter().position(|b| b.id == id) {
            self.drops.remove(i);
            self.publish_drops();
            if let Err(message) = result { self.drop_notice(&message); }
        }
    }

    pub(super) fn start_drop(&mut self, target: PasteTarget, paths: Vec<String>) {
        let Some(slot) = pinned_slot(&self.slots, &target.host, &target.session, &target.block, &target.connection)
            .filter(|s| s.key == self.active)
        else { return self.drop_notice(TARGET_LOST) };
        let (Some(control), Some(endpoint)) = (slot.control.clone().filter(|c| !c.is_closed()), slot.endpoint.clone())
        else { return self.drop_notice(TARGET_LOST) };
        if self.drops.iter().any(|b| b.target.host == target.host && b.target.block == target.block) {
            return self.drop_notice("A file drop is already in progress in this pane.");
        }
        let local = slot.local_files();
        let mut items = Vec::new();
        let mut files = Vec::new();
        for path in paths {
            let Some(path) = drop_path(&path) else {
                return self.drop_notice("Only local paths without control characters can be dropped.");
            };
            let name = Path::new(path).file_name().unwrap().to_string_lossy().into_owned();
            let (cancel, cancelled) = oneshot::channel();
            items.push(Item { name, progress: -1, cancel: Some(cancel) });
            files.push((path.to_owned(), cancelled));
        }
        let target = Arc::new(target);
        let id = self.next_token;
        self.next_token += 1;
        let worker = Worker { id, target: target.clone(), control, endpoint, local, tx: self.tx.clone() };
        let task = tokio::spawn(async move {
            let result = worker.run(files).await;
            let _ = worker.tx.send(HostMsg::DropFinished(id, result));
        }).abort_handle();
        self.drops.push(Batch { id, target, items, task });
        self.publish_drops();
    }
}

// A trailing slash makes even symlink_metadata follow a directory link.
fn drop_path(path: &str) -> Option<&str> {
    let path = path.trim_end_matches('/');
    (valid_path(path) && Path::new(path).file_name().is_some()).then_some(path)
}

fn valid_path(path: &str) -> bool {
    path.starts_with('/') && !path.starts_with("//") && path.len() <= 4096 &&
        !path.contains(['\u{fffd}', '\\']) && !path.chars().any(char::is_control) &&
        !path.split('/').any(|part| matches!(part, "." | ".."))
}

#[derive(Debug, PartialEq)]
struct Shell {
    pid: u64,
    name: String,
    cwd: String,
}

impl Shell {
    fn parse(process: &Value) -> Option<Self> {
        // Use the actual foreground process, never untrusted OSC 7 output.
        let fg = &process["foreground"];
        let name = fg["name"].as_str()?;
        let cwd = fg["cwd"].as_str()?;
        let pid = fg["pid"].as_u64()?;
        if pid == 0 || !valid_path(cwd) || !matches!(name, "sh" | "bash" | "zsh" | "dash" | "ash" | "ksh" | "fish") {
            return None;
        }
        Some(Self { pid, name: name.to_owned(), cwd: cwd.to_owned() })
    }
}

struct Worker {
    id: u64,
    target: Arc<PasteTarget>,
    control: Control,
    endpoint: Endpoint,
    local: bool,
    tx: mpsc::UnboundedSender<HostMsg>,
}

impl Worker {
    async fn shell(&self) -> Result<Shell, String> {
        let t = &self.target;
        let view = self.control.call("session.view", json!({"session_id": t.session}))
            .await.map_err(|_| TARGET_LOST)?;
        if view["session_id"] != t.session || !image_view_matches(&view, &t.block, false) {
            return Err(TARGET_LOST.to_string());
        }
        let process = self.control.call("com.superlogical.terminal.process",
            json!({"session_id": t.session, "block_id": t.block, "args": {}}))
            .await.map_err(|_| TARGET_LOST)?;
        Shell::parse(&process).ok_or_else(|| "Drop files at a supported Unix shell prompt.".to_owned())
    }

    async fn run(&self, files: Vec<(String, oneshot::Receiver<()>)>) -> Result<(), String> {
        let shell = self.shell().await?;
        let mut pasted = Vec::new();
        for (i, (path, mut cancelled)) in files.into_iter().enumerate() {
            let _ = self.tx.send(HostMsg::DropProgress(self.id, i, 0));
            let dest = tokio::select! {
                biased;
                _ = &mut cancelled => continue,
                result = self.copy(&shell, i, path) => result.map_err(|reason| {
                    if self.local || pasted.is_empty() { return reason; }
                    format!("{reason} Earlier uploads are in the original folder. No paths were pasted.")
                })?,
            };
            let _ = self.tx.send(HostMsg::DropProgress(self.id, i, 100));
            pasted.push((dest, cancelled));
        }
        // A transfer can outlive a shell, cd, tab switch or reconnect.
        // Verify the shell again, then paste once on this exact socket.
        if pasted.is_empty() { return Ok(()); }
        if self.shell().await.as_ref() != Ok(&shell) {
            return Err("The shell or folder changed. Check the original folder. No paths were pasted.".into());
        }
        let mut text = String::new();
        for (path, mut cancel) in pasted {
            if matches!(cancel.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
                text.push_str(&quote(&path));
                text.push(' ');
            }
        }
        if text.is_empty() { return Ok(()); }
        if text.len() > 450 * 1024 {
            return Err("The paths are too long to paste together. Check the original folder.".into());
        }
        let t = &self.target;
        self.control.call("block.event", json!({
            "session_id": t.session, "block_id": t.block,
            "event": {"type":"paste", "payload":{"text":text}}
        })).await.map_err(|_| "Could not confirm the paste. Check the original terminal before retrying.")?;
        Ok(())
    }

    async fn copy(&self, shell: &Shell, index: usize, path: String) -> Result<String, String> {
        if self.local {
            let info = tokio::task::spawn_blocking(move || (std::fs::symlink_metadata(&path), path))
                .await.map_err(|_| "Could not check the local file.")?;
            return match info {
                (Ok(meta), path) if meta.is_file() || meta.is_dir() => Ok(path),
                _ => Err("Drop a regular file or folder, without symbolic links.".into()),
            };
        }
        let (sender, chunks) = mpsc::channel(4);
        let cancelled = sender.clone();
        let tree = tokio::task::spawn_blocking(move || archive::Tree::scan(path, &cancelled))
            .await.map_err(|_| "Could not inspect the dropped files.")??;
        let t = &self.target;
        let listing = self.control.call("com.superlogical.terminal.list_dir", json!({
            "session_id": t.session, "block_id": t.block,
            "args": {"path": shell.cwd, "files": true, "prefix": tree.name}
        })).await.map_err(|_| "Could not check the destination folder.")?;
        if listing["status"] != "ok" || listing["path"] != shell.cwd || listing["truncated"] != false ||
            listing["entries"].as_array().is_none_or(|entries| !entries.is_empty()) {
            return Err("The destination already exists or could not be checked.".into());
        }
        let dest = format!("{}/{}", shell.cwd.trim_end_matches('/'), tree.name);
        if !valid_path(&dest) { return Err("The destination path is too long.".into()); }
        let (count, bytes) = (tree.count(), tree.bytes);
        let tx = self.tx.clone();
        let id = self.id;
        tokio::task::spawn_blocking(move || tree.write(sender, |percent| {
            let _ = tx.send(HostMsg::DropProgress(id, index, percent));
        }));
        rex_client::upload_archive(&self.control, &self.endpoint, &t.session, &shell.cwd, count, bytes, chunks)
            .await.map_err(|e| e.to_string())?;
        Ok(dest)
    }
}

// Single quotes are literal for all supported shells. Backslashes and control
// characters are refused in paths so fish and a POSIX shell agree here.
fn quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_urls_keep_the_last_component_visible_to_symlink_checks() {
        assert_eq!(drop_path("/home/me/dir///"), Some("/home/me/dir"));
        for bad in ["/", "///", "//host/dir/", "/home/me/../"] {
            assert_eq!(drop_path(bad), None);
        }
    }

    #[test]
    fn only_shell_process_cwd_is_used() {
        let mut proc = json!({
            "child": {"pid": 99, "name": "bash", "cwd": "/other"},
            "foreground": {"pid": 100, "name": "vim", "cwd": "/work"},
            "pwd": "file:///from-title"
        });
        assert!(Shell::parse(&proc).is_none());
        proc["foreground"]["name"] = "zsh".into();
        let shell = Shell::parse(&proc).unwrap();
        assert_eq!(shell.cwd, "/work");
        proc["foreground"]["pid"] = 101.into();
        assert_ne!(shell, Shell::parse(&proc).unwrap());
        proc["foreground"]["cwd"] = Value::Null;
        assert!(Shell::parse(&proc).is_none());
    }

    #[test]
    fn dropped_paths_are_one_quoted_word_without_control_sequences() {
        for bad in ["relative", "//network", "/tmp/../etc", "/bad\nfile", "/tmp/a\u{1b}[201~", "/tmp/a\\b"] {
            assert!(!valid_path(bad), "{bad:?}");
        }
        let file = "/tmp/it’s Jo's $(echo test); $file";
        assert!(valid_path(file));
        assert_eq!(quote(file), "'/tmp/it’s Jo'\\''s $(echo test); $file'");
    }
}
