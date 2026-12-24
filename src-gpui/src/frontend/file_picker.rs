//! A CSV snapshot, configuration or history folder picker stays exclusive
//! until cancellation or handoff. The lease also releases on window
//! destruction and task errors.
use super::{Context, Desktop, Window, label, widgets::ToastKind};
use crate::platform::file_picker::Pick;
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

/// The longest part of a suggested file name made from interface text, in
/// characters.
const LONGEST_NAME_PART: usize = 80;

/// Interface text as part of a suggested file name: a character Windows does
/// not take in one, or one that is not shown, becomes `_`. The text need not
/// come from Argus's own catalogs, and a separator would name another folder.
pub(super) fn file_name_part(text: &str) -> String {
    text.trim()
        .chars()
        .take(LONGEST_NAME_PART)
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() || argus_plugin::is_hidden(c) => '_',
            c => c,
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Slot(Weak<()>);

impl Slot {
    fn acquire(&mut self) -> Option<Arc<()>> {
        if self.0.upgrade().is_some() {
            return None;
        }
        let lease = Arc::new(());
        self.0 = Arc::downgrade(&lease);
        Some(lease)
    }
}

pub(super) struct Picker {
    _lease: Arc<()>,
    result: smol::channel::Receiver<Option<PathBuf>>,
    kind: &'static str,
    started: Instant,
}

impl Picker {
    pub(super) async fn choose(&self) -> Option<PathBuf> {
        let selected = self.result.recv().await.ok().flatten();
        log::info!(
            "file dialog returned; kind={}; selected={}; elapsed_ms={}",
            self.kind,
            selected.is_some(),
            self.started.elapsed().as_millis()
        );
        selected
    }
}

impl Desktop {
    pub(super) fn start_picker(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        kind: &'static str,
        dialog: rfd::FileDialog,
        pick: Pick,
    ) -> Option<Picker> {
        let lease = self.overlay.file_picker.acquire()?;
        let elevated = self.held.info.elevated;
        let pinned = self.keeps_on_top();
        let started = Instant::now();
        let Ok(result) = crate::platform::file_picker::start(window, elevated, dialog, pick) else {
            self.notify_toast(ToastKind::Error, label("host.pickFailed"));
            cx.notify();
            return None;
        };
        log::info!("file dialog started; kind={kind}; elevated={elevated}; pinned={pinned}");
        let waiting = result.clone();
        cx.background_executor().spawn(async move {
            smol::Timer::after(Duration::from_secs(10)).await;
            if !waiting.is_closed() && waiting.is_empty() {
                log::info!("file dialog still waiting; kind={kind}; elevated={elevated}; pinned={pinned}");
            }
        }).detach();
        Some(Picker {
            _lease: lease,
            result,
            kind,
            started,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{LONGEST_NAME_PART, Slot, file_name_part};

    #[test]
    fn interface_text_cannot_leave_the_suggested_folder() {
        assert_eq!(file_name_part(" 进程-列表 "), "进程-列表");
        assert_eq!(file_name_part("..\\..\\a/b:c"), ".._.._a_b_c");
        assert_eq!(file_name_part("a\r\n\u{202e}gpj.exe"), "a___gpj.exe");
        assert_eq!(
            file_name_part(&"x".repeat(LONGEST_NAME_PART * 2)).len(),
            LONGEST_NAME_PART
        );
    }

    #[test]
    fn cancellation_or_completion_releases_the_picker() {
        let mut slot = Slot::default();
        let first = slot.acquire().unwrap();
        assert!(slot.acquire().is_none());
        drop(first);
        assert!(slot.acquire().is_some());
    }
}
