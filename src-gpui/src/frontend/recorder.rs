//! Global hotkey rules and recording.
//!
//! Which combinations are refused, and the key table, are the host's
//! (`crate::hotkey`); this side adds the warnings. Native messages supply virtual
//! keys and modifiers; synthetic input uses the layout-aware character fallback.
//! Modifiers precede the main key; release commits the chord so auto-repeat
//! cannot trigger a newly registered hotkey while the key is still held.
use crate::hotkey::{self, ALT, CTRL, HotkeyError, Key, SHIFT, WIN, key_by_code, stored_form};
use serde::Deserialize;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}
impl Mods {
    fn any(&self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }

    /// The bits `crate::hotkey` takes.
    fn bits(self) -> u32 {
        u32::from(self.ctrl) * CTRL
            + u32::from(self.alt) * ALT
            + u32::from(self.shift) * SHIFT
            + u32::from(self.win) * WIN
    }
}

/// What the rules say about a combination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    /// Refused, for the reason named (a `settings.hotkey.issue.*` key).
    Block(&'static str),
    /// Allowed after a confirmation (`settings.hotkey.warning.*` keys).
    Warn(Vec<&'static str>),
}

/// Parses and judges a combination in one go.
pub fn judge(text: &str) -> Verdict {
    let a = match hotkey::parse(text).and_then(|a| hotkey::check(&a).map(|()| a)) {
        Ok(a) => a,
        Err(issue) => return Verdict::Block(issue.as_str()),
    };
    let (key, mods, name) = (a.key(), a.modifiers(), a.canonical());
    let in_app = (1..=7)
        .any(|n| name == format!("Ctrl+Digit{n}") || name == format!("Ctrl+Numpad{n}"))
        || name == "Ctrl+KeyF"
        || name == "Ctrl+Shift+KeyF";
    let f_key = key.group == "function" || key.group == "extra";
    let shift_function = mods == SHIFT && key.group == "function";
    let apart = mods & WIN != 0 || mods & (CTRL | ALT) == (CTRL | ALT) || f_key;
    let mut warnings = Vec::new();
    if in_app {
        warnings.push("inApp");
    } else if name == "Ctrl+Space" {
        warnings.push("imeSwitch");
    } else if shift_function || !apart {
        warnings.push("common");
    }
    if key.group == "numpad" {
        warnings.push("numpad");
    }
    if key.code == "PrintScreen" {
        warnings.push("printScreen");
    }
    if warnings.is_empty() {
        Verdict::Ok
    } else {
        Verdict::Warn(warnings)
    }
}

/// Printable keys follow the keyboard layout; control keys keep their familiar names.
fn key_name(key: &Key) -> String {
    if let Some(label) = crate::hotkey::character_label(&key.code) {
        return label;
    }
    if let Some(label) = &key.label {
        return label.clone();
    }
    match key.group.as_str() {
        "letter" => key.code[3..].to_owned(),
        "digit" => key.code[5..].to_owned(),
        _ => key.code.clone(),
    }
}

/// One part of an accelerator as printed on a keyboard.
pub fn key_label(part: &str) -> String {
    match part.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => return "Ctrl".into(),
        "alt" => return "Alt".into(),
        "shift" => return "Shift".into(),
        "super" | "win" | "meta" => return "Win".into(),
        _ => {}
    }
    let code = if part.eq_ignore_ascii_case("numpadenter") {
        "Enter"
    } else {
        part
    };
    match key_by_code(code) {
        Some(key) if key.code == "Space" => super::theme::label("common.keys.space"),
        Some(key) => key_name(key),
        None => part.to_owned(),
    }
}

/// The keys of an accelerator, in order; empty when there is none.
pub fn shortcut_keys(accelerator: &str) -> Vec<String> {
    if accelerator.is_empty() {
        return vec![];
    }
    accelerator
        .split('+')
        .map(|part| key_label(part.trim()))
        .collect()
}

/// An accelerator as text, e.g. `Ctrl+Alt+Esc`.
pub fn shortcut_text(accelerator: &str) -> String {
    shortcut_keys(accelerator).join("+")
}

/// Why nothing was committed, or what the keys did not do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hint {
    NoKey,
    Order,
    LockKey,
    MultipleKeys,
    Unsupported(String),
}

/// A key of the chord being recorded, as shown while recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChordKey {
    Modifier(&'static str),
    Lock,
    Key(String),
}

#[derive(Clone, Default, Debug)]
pub struct Recording {
    /// Modifiers down now.
    pub mods: Mods,
    /// Ordinary keys down now, by GPUI key name.
    pub keys: Vec<String>,
    /// Every key pressed since the keys were last all up, in order.
    pub chord: Vec<ChordKey>,
    /// The main key and the combination it makes, until it comes up.
    pub pending: Option<(String, String, Mods)>,
    /// A modifier went down after the main key.
    pub order: bool,
    pub hint: Option<Hint>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Cancel,
    Disable,
    Commit(String),
}

/// The table code for a GPUI key name; `shift` says whether the layout's
/// shifted character stood for the key with Shift held.
fn table_code(key: &str) -> Option<(String, bool)> {
    if let Some(key) = key_by_code(key) {
        return Some((key.code.clone(), false));
    }
    if key.chars().count() == 1 {
        return crate::hotkey::character_key(key);
    }
    let plain = |code: &str| Some((code.to_owned(), false));
    match key {
        k if k.len() >= 2
            && k.starts_with('f')
            && k[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) =>
        {
            Some((format!("F{}", &k[1..]), false))
        }
        "escape" => plain("Escape"),
        "enter" => plain("Enter"),
        "space" => plain("Space"),
        "backspace" => plain("Backspace"),
        "tab" => plain("Tab"),
        "menu" => plain("ContextMenu"),
        "up" => plain("ArrowUp"),
        "down" => plain("ArrowDown"),
        "left" => plain("ArrowLeft"),
        "right" => plain("ArrowRight"),
        "home" => plain("Home"),
        "end" => plain("End"),
        "pageup" => plain("PageUp"),
        "pagedown" => plain("PageDown"),
        "insert" => plain("Insert"),
        "delete" => plain("Delete"),
        _ => None,
    }
}

impl Recording {
    /// The modifiers changed (GPUI reports them apart from other keys).
    pub fn modifiers(&mut self, mods: Mods, capslock_changed: bool) -> Effect {
        if capslock_changed {
            if self.mods == Mods::default() && self.keys.is_empty() {
                self.chord.clear();
                self.order = false;
            }
            if !self.chord.contains(&ChordKey::Lock) {
                self.chord.push(ChordKey::Lock);
            }
            self.hint = Some(Hint::LockKey);
            return Effect::None;
        }
        let before = self.mods;
        if !before.any() && self.keys.is_empty() && mods.any() {
            self.chord.clear();
            self.order = false;
            self.hint = None;
        }
        for (was, now, name) in [
            (before.ctrl, mods.ctrl, "Ctrl"),
            (before.alt, mods.alt, "Alt"),
            (before.shift, mods.shift, "Shift"),
            (before.win, mods.win, "Win"),
        ] {
            if now && !was {
                if !self.chord.contains(&ChordKey::Modifier(name)) {
                    self.chord.push(ChordKey::Modifier(name));
                }
                // A modifier the main key went down without: pressed too late.
                if let Some((_, _, held)) = &self.pending {
                    let had = match name {
                        "Ctrl" => held.ctrl,
                        "Alt" => held.alt,
                        "Shift" => held.shift,
                        _ => held.win,
                    };
                    if !had {
                        self.order = true;
                    }
                }
            }
        }
        self.mods = mods;
        self.settle()
    }

    /// A key other than a modifier went down.
    pub fn key_down(&mut self, key: &str, mods: Mods, repeat: bool) -> Effect {
        if repeat {
            return Effect::None;
        }
        if !self.mods.any() && self.keys.is_empty() {
            self.chord.clear();
            self.order = false;
            self.hint = None;
        }
        self.mods = Mods {
            shift: self.mods.shift || mods.shift,
            ..mods
        };
        // Tab and Shift+Tab move the focus on, out of the recording.
        if key.eq_ignore_ascii_case("tab") && !mods.ctrl && !mods.alt && !mods.win {
            *self = Recording::default();
            return Effect::Cancel;
        }
        if !mods.any() && self.keys.is_empty() {
            if key.eq_ignore_ascii_case("escape") {
                *self = Recording::default();
                return Effect::Cancel;
            }
            if key.eq_ignore_ascii_case("backspace") {
                *self = Recording::default();
                return Effect::Disable;
            }
        }
        let mapped = table_code(key);
        let identity = mapped.as_ref().map_or(key, |(code, _)| code.as_str());
        let others = self.keys.iter().any(|k| k != identity);
        if !self.keys.iter().any(|k| k == identity) {
            self.keys.push(identity.to_owned());
        }
        let label = mapped
            .as_ref()
            .and_then(|(code, _)| key_by_code(code))
            .map(key_name)
            .unwrap_or_else(|| key.to_uppercase());
        let entry = ChordKey::Key(label.clone());
        if !self.chord.contains(&entry) {
            self.chord.push(entry);
        }
        // Another ordinary key still down: a hotkey is modifiers and one key.
        if others {
            self.pending = None;
            self.hint = Some(Hint::MultipleKeys);
            return Effect::None;
        }
        let Some((code, shifted)) = mapped else {
            self.pending = None;
            self.hint = Some(Hint::Unsupported(label));
            return Effect::None;
        };
        let held = Mods {
            shift: mods.shift || shifted,
            ..mods
        };
        self.pending = Some((code.clone(), stored_form(held.bits(), &code), held));
        self.order = false;
        self.hint = None;
        Effect::None
    }

    /// A key other than a modifier came up.
    pub fn key_up(&mut self, key: &str) -> Effect {
        let mapped = table_code(key);
        let key = mapped.as_ref().map_or(key, |(code, _)| code.as_str());
        self.keys.retain(|k| k != key);
        if let Some((pending, hotkey, _)) = self.pending.clone()
            && pending == key
        {
            self.pending = None;
            if self.order {
                self.hint = Some(Hint::Order);
                return Effect::None;
            }
            return Effect::Commit(hotkey);
        }
        self.settle()
    }

    /// Everything up and no main key: modifiers alone (CapsLock aside).
    fn settle(&mut self) -> Effect {
        let only_modifiers = self
            .chord
            .iter()
            .any(|k| matches!(k, ChordKey::Modifier(_)))
            && !self.chord.iter().any(|k| matches!(k, ChordKey::Key(_)));
        if !self.mods.any()
            && self.keys.is_empty()
            && only_modifiers
            && matches!(self.hint, None | Some(Hint::LockKey))
        {
            self.hint = Some(Hint::NoKey);
        }
        Effect::None
    }

    /// Modifiers are held without an ordinary key (Shift alone aside): the
    /// main key may be one that Windows or another program takes first.
    pub fn waiting_for_key(&self) -> bool {
        self.pending.is_none()
            && self.keys.is_empty()
            && (self.mods.ctrl || self.mods.alt || self.mods.win)
    }
}

/// Why `shortcut` is refused.
pub(in crate::frontend) fn issue_text(issue: &str, shortcut: &str) -> String {
    let key = shortcut.rsplit('+').next().unwrap_or_default().trim();
    argus_core::i18n::format(
        &format!("settings.hotkey.issue.{issue}"),
        &[
            ("shortcut", &shortcut_text(shortcut)),
            ("key", &key_label(key)),
        ],
    )
}

/// Why the hotkey is not active or was not changed.
pub(in crate::frontend) fn hotkey_error_text(error: &HotkeyError) -> String {
    match error {
        HotkeyError::Invalid { shortcut, issue } => argus_core::tr!(
            "settings.hotkey.error.invalid",
            shortcut = shortcut_text(shortcut),
            reason = issue_text(issue.as_str(), shortcut)
        ),
        HotkeyError::Taken { shortcut } => argus_core::tr!(
            "settings.hotkey.error.taken",
            shortcut = shortcut_text(shortcut)
        ),
        HotkeyError::Failed { shortcut, code } => argus_core::tr!(
            "settings.hotkey.error.failed",
            shortcut = shortcut_text(shortcut),
            code = code
        ),
        HotkeyError::SaveFailed => super::theme::label("settings.hotkey.error.saveFailed"),
    }
}

/// Why a change to the hotkey failed, from the error of the command that
/// made it: the host's own words where it gave some, else what the error
/// says of the hotkey. A failure of another kind reads as a save that failed.
pub(in crate::frontend) fn hotkey_failure_text(error: &serde_json::Value) -> Option<String> {
    if error.is_null() {
        return None;
    }
    if !error["kind"].is_string() {
        return error.as_str().map(str::to_owned);
    }
    let error = HotkeyError::deserialize(error).unwrap_or(HotkeyError::SaveFailed);
    Some(hotkey_error_text(&error))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases the host tests too, including the warnings it does not give.
    #[test]
    fn verdicts_match_the_shared_cases() {
        #[derive(Deserialize)]
        struct Case {
            hotkey: String,
            level: String,
            #[serde(default)]
            issue: Option<String>,
            #[serde(default)]
            warnings: Vec<String>,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../tests/hotkey-cases.json")).unwrap();
        for case in cases {
            let verdict = judge(&case.hotkey);
            match case.level.as_str() {
                "block" => assert_eq!(
                    verdict,
                    Verdict::Block(match case.issue.as_deref().unwrap() {
                        "invalid" => "invalid",
                        "noKey" => "noKey",
                        "unsupported" => "unsupported",
                        "lockKey" => "lockKey",
                        "needsModifier" => "needsModifier",
                        "reserved" => "reserved",
                        "taskManager" => "taskManager",
                        other => {
                            assert_eq!(other, "editing", "{}", case.hotkey);
                            "editing"
                        }
                    }),
                    "{}",
                    case.hotkey
                ),
                "warn" => {
                    let Verdict::Warn(warnings) = verdict else {
                        panic!("{} should warn", case.hotkey);
                    };
                    assert_eq!(warnings, case.warnings, "{}", case.hotkey);
                }
                _ => assert_eq!(verdict, Verdict::Ok, "{}", case.hotkey),
            }
        }
    }

    #[test]
    fn records_modifiers_then_commits_on_key_up() {
        let mut r = Recording::default();
        let ctrl_alt = Mods {
            ctrl: true,
            alt: true,
            ..Mods::default()
        };
        assert_eq!(r.modifiers(ctrl_alt, false), Effect::None);
        assert!(r.waiting_for_key());
        assert_eq!(r.key_down("KeyK", ctrl_alt, false), Effect::None);
        assert_eq!(r.key_down("KeyK", ctrl_alt, true), Effect::None);
        assert_eq!(r.key_up("KeyK"), Effect::Commit("Ctrl+Alt+KeyK".into()));
    }

    #[test]
    fn a_late_modifier_is_an_order_hint() {
        let mut r = Recording::default();
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        r.key_down("KeyK", ctrl, false);
        r.modifiers(Mods { alt: true, ..ctrl }, false);
        assert_eq!(r.key_up("KeyK"), Effect::None);
        assert_eq!(r.hint, Some(Hint::Order));
    }

    #[test]
    fn escape_cancels_and_backspace_turns_off() {
        let mut r = Recording::default();
        assert_eq!(r.key_down("escape", Mods::default(), false), Effect::Cancel);
        assert_eq!(
            r.key_down("backspace", Mods::default(), false),
            Effect::Disable
        );
    }

    #[test]
    fn shifted_keys_keep_shift_in_the_recorded_chord() {
        let mut r = Recording::default();
        let ctrl = Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        };
        r.key_down("Digit1", ctrl, false);
        r.modifiers(
            Mods {
                shift: false,
                ..ctrl
            },
            false,
        );
        assert_eq!(
            r.key_up("Digit1"),
            Effect::Commit("Ctrl+Shift+Digit1".into())
        );
    }

    #[test]
    fn modifiers_alone_say_a_key_is_missing() {
        let mut r = Recording::default();
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        r.modifiers(ctrl, false);
        r.modifiers(Mods::default(), false);
        assert_eq!(r.hint, Some(Hint::NoKey));
    }

    #[test]
    fn key_release_matches_the_code_after_character_or_case_changes() {
        let mut r = Recording::default();
        let mods = Mods {
            ctrl: true,
            ..Mods::default()
        };
        r.key_down("enter", mods, false);
        assert_eq!(r.key_up("Enter"), Effect::Commit("Ctrl+Enter".into()));
        assert!(r.keys.is_empty());
        assert_eq!(r.key_down("Escape", Mods::default(), false), Effect::Cancel);
    }
}
