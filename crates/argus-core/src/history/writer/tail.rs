//! The sampler's side of the `.tail` files: every frame of the open chunk is written to the
//! active generation before it is sealed, so a crash loses nothing the reopen cannot replay.
//! A seal rotates frames into the other generation; the worker deletes the old one once the
//! chunk is durable and prepares its file for the next rotation, so the sampler itself needs
//! no file system call on most frames.
use super::*;

/// Creates a fresh `.tail` at `path` (the name must be free).
pub(super) fn create_tail_file(path: &Path) -> io::Result<File> {
    let mut tf = open_writable_create_new(path)?;
    if let Err(e) = tf.write_all(v5::V5_TAIL_MAGIC) {
        drop(tf);
        let _ = maintenance::remove_if_exists(path);
        return Err(e);
    }
    Ok(tf)
}

/// Fails when `add` more bytes would take a `.tail` of `held` bytes past what a replay reads of
/// one file (`MAX_TAIL_FILE_BYTES`); the reopen sets such a file aside unread.
#[inline]
fn check_tail_size(held: u64, add: u64) -> io::Result<()> {
    if held.saturating_add(add) > lz::MAX_TAIL_FILE_BYTES as u64 {
        return Err(io::Error::other("history tail reached its size limit"));
    }
    Ok(())
}

impl V5DayWriter {
    #[inline]
    pub(super) fn active_tail_path(&self) -> PathBuf {
        tail_path_gen(&self.hist_path, self.tail_gen)
    }

    /// Opens the active generation's `.tail`: the worker's standby file, or one opened here.
    /// While the worker is still creating that file this returns `Ok(false)` at once and the
    /// caller keeps the packet for the next frame: the sampler never waits for the worker, and
    /// the file must not be opened twice.
    fn open_active_tail(&mut self) -> io::Result<bool> {
        let g = self.tail_gen & 1;
        let standby = {
            let slot = lock(&self.shared.standby_tails[g]);
            #[cfg(test)]
            let slot =
                hooks::wait_while_preparing(slot, &self.shared.standby_ready, &self.hist_path);
            let mut slot = slot;
            if slot.preparing {
                return Ok(false);
            }
            slot.active_on_sampler = true;
            slot.standby.take()
        };
        if let Some(tf) = standby {
            self.tail_file = Some(tf);
            self.tail_len = v5::V5_TAIL_MAGIC.len() as u64;
            return Ok(true);
        }
        let path = self.active_tail_path();
        let t0 = DiagClock::start();
        // A `.tail` left at the name is appended to, never truncated: it may hold frames that
        // only a reopen can replay.
        let (tf, len) = match create_tail_file(&path) {
            Ok(created) => (created, v5::V5_TAIL_MAGIC.len() as u64),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let mut existing = open_writable(&path)?;
                let mut len = existing.metadata()?.len();
                if len == 0 {
                    existing.write_all(v5::V5_TAIL_MAGIC)?;
                    len = v5::V5_TAIL_MAGIC.len() as u64;
                } else if len >= v5::V5_TAIL_MAGIC.len() as u64 {
                    let mut hdr = [0u8; 5];
                    existing.rewind()?;
                    existing.read_exact(&mut hdr)?;
                    if &hdr != v5::V5_TAIL_MAGIC {
                        return Err(invalid());
                    }
                    existing.seek(SeekFrom::End(0))?;
                } else {
                    return Err(invalid());
                }
                (existing, len)
            }
            Err(e) => return Err(e),
        };
        let open_ns = t0.ns();
        diag_add(Diag::TailRotateNs, open_ns);
        diag_max(Diag::SamplerMaxTailOpenNs, open_ns);
        self.tail_file = Some(tf);
        self.tail_len = len;
        Ok(true)
    }

    /// Appends `pkt` to the active `.tail`. `Ok(false)`: kept in `tail_backlog` until the
    /// worker has created the file. An error disables the `.tail` for the day; so does a file
    /// that would outgrow what a replay reads (`MAX_TAIL_FILE_BYTES`), which happens only when
    /// rotation has been impossible for hours, or when the day's first write appends to a long
    /// `.tail` left at the name.
    pub(super) fn write_tail_packet(&mut self, pkt: &[u8]) -> io::Result<bool> {
        self.tail_touched = true;
        let add = self.tail_backlog.len().saturating_add(pkt.len()) as u64;
        #[cfg(test)]
        if hooks::take_test_tail_write_failure(&self.hist_path) {
            return Err(io::Error::other("injected history tail write failure"));
        }
        if self.tail_file.is_none() {
            // Until the file is open it counts as the header a new one starts with, so that
            // the packets kept for it still fit once the worker hands it over.
            check_tail_size(v5::V5_TAIL_MAGIC.len() as u64, add)?;
            if !self.open_active_tail()? {
                self.tail_backlog.extend_from_slice(pkt);
                return Ok(false);
            }
        }
        // Once open it counts as long as it is: a `.tail` left at the name is appended to.
        check_tail_size(self.tail_len, add)?;
        let Some(tf) = self.tail_file.as_mut() else {
            return Err(invalid());
        };
        let tw0 = DiagClock::start();
        if !self.tail_backlog.is_empty() {
            tf.write_all(&self.tail_backlog)?;
        }
        tf.write_all(pkt)?;
        tf.flush()?;
        diag_max(Diag::SamplerMaxTailWriteNs, tw0.ns());
        self.tail_len = self.tail_len.saturating_add(add);
        if !self.tail_backlog.is_empty() {
            self.tail_backlog = Vec::new();
        }
        Ok(true)
    }

    /// Asks the worker to create a standby file for `generation` if it is released and nobody
    /// has it yet.
    fn request_standby(&mut self, generation: usize) {
        let V5Backend::Async { worker, .. } = &self.backend else {
            return;
        };
        let g = generation & 1;
        if !self.shared.gen_released[g].load(Ordering::Acquire) {
            return;
        }
        let taken = {
            let s = lock(&self.shared.standby_tails[g]);
            s.standby.is_some() || s.active_on_sampler || s.preparing
        };
        if !taken {
            self.tail_touched = true;
            let _ = worker.push(
                V5WorkerCmd::PrepareStandby {
                    generation: g,
                    path: tail_path_gen(&self.hist_path, g),
                },
                0,
            );
        }
    }

    /// Has the worker prepare the next generation's file while the chunk fills.
    pub(super) fn maybe_prepare_alt_standby_tail(&mut self) {
        if self.tail_disabled || self.shared.tails_pinned() {
            return;
        }
        self.ensure_backend_ready();
        // A queued seal prepares the generation itself once it has released it.
        if let V5Backend::Async { worker, .. } = &self.backend
            && worker.is_empty()
        {
            self.request_standby((self.tail_gen & 1) ^ 1);
        }
    }

    /// Has the worker create the first `.tail` before the first frame needs it.
    pub(super) fn warm_background_tail(&mut self) {
        if self.tail_touched
            || self.tail_disabled
            || self.closing_inline
            || self.tail_file.is_some()
            || self.shared.tails_pinned()
        {
            return;
        }
        self.ensure_backend_ready();
        self.request_standby(self.tail_gen & 1);
    }

    /// Rotates from `gen` to `gen ^ 1` once the worker has deleted `gen ^ 1` and confirmed its
    /// name free; the old handle goes to the worker with the seal, since closing it can wait for
    /// file system filters. When the new file is not at hand (the worker is still creating it,
    /// or creating it here fails) nothing rotates: frames keep going to the current generation
    /// and the next seal tries again.
    pub(super) fn rotate_tail_generation(&mut self) -> RotatedTail {
        self.tail_lz.reset();
        if self.tail_disabled || self.tail_file.is_none() || self.shared.tails_pinned() {
            return (None, None);
        }
        let old_gen = self.tail_gen & 1;
        let next_gen = old_gen ^ 1;
        if !self.shared.gen_released[next_gen].load(Ordering::Acquire) {
            return (None, None);
        }
        let t0 = DiagClock::start();
        let standby = {
            let mut slot = lock(&self.shared.standby_tails[next_gen]);
            if slot.preparing {
                return (None, None);
            }
            slot.active_on_sampler = true;
            slot.standby.take()
        };
        let next_file = match standby {
            Some(tf) => tf,
            None => {
                let next_path = tail_path_gen(&self.hist_path, next_gen);
                match create_tail_file(&next_path) {
                    Ok(tf) => tf,
                    Err(e) => {
                        lock(&self.shared.standby_tails[next_gen]).active_on_sampler = false;
                        if !self.rotation_failure_logged {
                            self.rotation_failure_logged = true;
                            crate::diagnostics::file_failure(
                                "history tail rotation",
                                &next_path,
                                &e,
                            );
                        }
                        return (None, None);
                    }
                }
            }
        };
        self.rotation_failure_logged = false;
        let old_path = tail_path_gen(&self.hist_path, old_gen);
        let old_file = self.tail_file.replace(next_file);
        self.tail_len = v5::V5_TAIL_MAGIC.len() as u64;
        self.tail_has_frames = false;
        self.shared.gen_released[old_gen].store(false, Ordering::Release);
        lock(&self.shared.standby_tails[old_gen]).active_on_sampler = false;
        self.tail_gen = next_gen;
        diag_add(Diag::TailRotateNs, t0.ns());
        (old_file, Some((old_gen, old_path)))
    }
}
