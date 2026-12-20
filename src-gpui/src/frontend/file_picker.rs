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
    use super::Slot;
    #[test]
    fn cancellation_or_completion_releases_the_picker() {
        let mut slot = Slot::default();
        let first = slot.acquire().unwrap();
        assert!(slot.acquire().is_none());
        drop(first);
        assert!(slot.acquire().is_some());
    }
}
