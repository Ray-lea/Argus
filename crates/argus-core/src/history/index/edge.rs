//! The time between two frames as the markers written in it tell it. Where
//! recording was switched off, that time is told as such, and a restart or
//! sleep before or after it keeps its own reason.
use super::*;

/// `Stamp::stop` of a marker: the recorder started, or recording was switched
/// off. A 3 is any other stop.
const START: u8 = 1;
const OFF: u8 = 2;

/// The last frame before a gap and the markers written since, oldest first.
/// A marker is a stamp without a span, its kind in `stop`.
#[derive(Clone)]
pub(in crate::history) struct Edge {
    pub(in crate::history) last: Stamp,
    pub(in crate::history) version: u8,
    pub(in crate::history) marks: Vec<Stamp>,
}

/// What `Edge::walk` found: the gaps, where the time after them starts, and
/// the last marker (or the frame).
struct Walk {
    gaps: Vec<Gap>,
    from: i64,
    at: Stamp,
}

impl Edge {
    /// Before the first frame of all, when markers tell that recording was off.
    pub(in crate::history) fn opening(marks: Vec<Stamp>) -> Option<Self> {
        let edge = Self::before(marks)?;
        edge.was_off().then_some(edge)
    }

    /// The time from the first of `marks` on.
    fn before(marks: Vec<Stamp>) -> Option<Self> {
        Some(Self {
            last: *marks.first()?,
            version: VERSION,
            marks,
        })
    }

    pub(in crate::history) fn then(mut self, later: Vec<Stamp>) -> Self {
        self.marks.extend(later);
        self
    }

    pub(in crate::history) fn end(&self) -> i64 {
        self.last.ts.saturating_add(self.last.span)
    }

    fn was_off(&self) -> bool {
        self.marks.iter().any(|m| m.stop == OFF)
    }

    /// The gaps up to the frame `next`. Without one, those known to have ended,
    /// and since when recording is off if it still is.
    pub(in crate::history) fn gaps(&self, next: Option<Stamp>) -> (Vec<Gap>, Option<i64>) {
        if !self.was_off() {
            let whole = next.and_then(|b| gap((self.last, self.version), b));
            return (whole.into_iter().collect(), None);
        }
        let Walk {
            mut gaps,
            mut from,
            at,
        } = self.walk(next);
        let Some(next) = next else {
            if at.stop != OFF {
                return (gaps, None);
            }
            if let Some(g) = gaps.pop_if(|g| g.reason == "off" && g.to == from) {
                from = g.from;
            }
            return (gaps, Some(from));
        };
        if from < next.ts {
            match gaps.last_mut() {
                Some(g) => g.to = next.ts,
                None => gaps.push(Gap {
                    from,
                    to: next.ts,
                    reason: "off",
                }),
            }
        }
        (gaps, None)
    }

    /// Tells the time from each marker to the next one. Time too short to have
    /// a reason goes to recording being off before it, else to the gap after it.
    fn walk(&self, next: Option<Stamp>) -> Walk {
        let mut gaps: Vec<Gap> = Vec::new();
        let mut from = self.end();
        let mut at = Stamp {
            stop: 0,
            ..self.last
        };
        for &to in self.marks.iter().chain(&next) {
            let end = next.map_or(to.ts, |b| to.ts.min(b.ts));
            let reason = self.reason(at, to);
            at = to;
            if end <= from {
                continue;
            }
            match gaps.last_mut().filter(|g| g.to == from) {
                Some(g) if reason.map_or(g.reason == "off", |r| g.reason == r) => g.to = end,
                _ => match reason {
                    Some(reason) => gaps.push(Gap {
                        from,
                        to: end,
                        reason,
                    }),
                    None => continue,
                },
            }
            from = end;
        }
        Walk { gaps, from, at }
    }

    /// Why nothing was recorded between two stamps in a row; `None` where nothing
    /// tells and the time is no longer than samples may be apart.
    fn reason(&self, a: Stamp, mut b: Stamp) -> Option<&'static str> {
        if a.stop == OFF {
            return Some("off");
        }
        let mut a = a;
        if a.stop == START {
            // The recorder ran from here on; a frame that says it started
            // (`first_edge`) means this very marker.
            a.stop = 0;
            if b.span > 0 {
                b.stop = 0;
            }
        }
        gap((a, self.version), b)
            .filter(|g| g.reason != "unknown" || g.to.saturating_sub(g.from) > MAX_CADENCE_MS)
            .map(|g| g.reason)
    }
}

impl Index {
    /// Takes a marker as written after the day's last frame so far.
    pub(super) fn push_mark(&mut self, kind: u8, ts: i64, boot: i64, awake: i64) {
        let marks = if self.first.is_some() {
            &mut self.tail_marks
        } else {
            &mut self.head_marks
        };
        if marks.len() < MAX_FRAMES {
            marks.push(Stamp {
                ts,
                span: 0,
                boot,
                awake,
                stop: kind,
            });
        }
    }

    /// The day's last frame and what its markers tell after it. Merged and v3
    /// days keep only how recording stopped.
    pub(in crate::history) fn gap_end(&self) -> Option<Edge> {
        let last = self.edges.map(|e| e[1]).or(self.last)?;
        let marks = if self.tail_marks.is_empty() && last.stop > START {
            vec![Stamp { span: 0, ..last }]
        } else {
            self.tail_marks.clone()
        };
        Some(Edge {
            last,
            version: self.version,
            marks,
        })
    }

    /// The gaps and the edges a merged day keeps, as it keeps no markers.
    /// Usually the edges are the first and the last frame. Where the markers
    /// before or after those tell more than one reason, the gaps told are kept
    /// too, and the edge is where the time not told yet ends or starts.
    pub(in crate::history) fn merged_gaps(&self) -> Option<(Vec<Gap>, [Stamp; 2])> {
        let (mut first, mut last) = (self.first?, self.last?);
        let midnight = self.day * DAY_MS;
        let mut gaps = Vec::new();
        if let Some(edge) = Edge::before(self.head_marks.clone()) {
            gaps = edge.walk(Some(first)).gaps;
            if !edge.was_off() && gaps.iter().all(|g| g.reason == "unknown") {
                gaps.clear();
            }
            if let Some(g) = gaps.last_mut() {
                g.to = first.ts;
            }
            gaps.retain_mut(|g| {
                g.from = g.from.max(midnight);
                g.from < g.to
            });
            if let Some(g) = gaps.first() {
                let awake = if g.from == edge.last.ts {
                    edge.last.awake
                } else {
                    -1
                };
                first = Stamp {
                    ts: g.from,
                    span: 1,
                    boot: edge.last.boot,
                    awake,
                    stop: START,
                };
            }
        }
        gaps.extend_from_slice(&self.gaps);
        let edge = self.gap_end()?;
        if edge.was_off() {
            let (told, off) = edge.gaps(None);
            let at = edge.marks.last()?;
            if let Some(to) = told.last().map(|g| g.to) {
                let end = off.unwrap_or(to);
                let ts = end - 1;
                // The file holds only times of its day.
                if end.div_euclid(DAY_MS) == self.day {
                    last = Stamp {
                        ts,
                        span: 1,
                        boot: at.boot,
                        awake: at.awake.saturating_sub(at.ts.saturating_sub(ts)).max(-1),
                        stop: if at.stop == START { 0 } else { at.stop },
                    };
                    gaps.extend(told);
                } else {
                    last.stop = OFF;
                }
            }
        }
        Some((gaps, [first, last]))
    }
}
