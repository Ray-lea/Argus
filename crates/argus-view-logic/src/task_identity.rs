//! The "Run new task" identity the dialog opens with.
//!
//! Only the current user's own two identities are remembered, and only the
//! one a task was last launched with: another account's credentials and the
//! SYSTEM and TrustedInstaller identities are never restored as a default.

use crate::prefs::Prefs;

/// The preference holding the current user's last chosen run identity.
pub const PREFERENCE: &str = "runTaskIdentity";

/// The identity the dialog starts with. Anything but a remembered
/// administrator starts with the standard identity.
pub fn default_identity(prefs: &Prefs) -> &'static str {
    match prefs.get::<String>(PREFERENCE, String::new()).as_str() {
        "administrator" => "administrator",
        _ => "standard",
    }
}

/// Remembers the identity a task was launched with for the next opening of
/// the dialog. Identities other than the current user's own leave the
/// remembered choice unchanged.
pub fn remember(prefs: &mut Prefs, identity: &str) {
    if !matches!(identity, "standard" | "administrator") {
        return;
    }
    if prefs.get::<String>(PREFERENCE, String::new()) == identity {
        return;
    }
    prefs.set(PREFERENCE, identity);
}

#[cfg(test)]
mod tests {
    use super::{PREFERENCE, default_identity, remember};
    use crate::prefs::{PreferenceStore, Prefs};
    use serde_json::Value;
    use std::{
        collections::BTreeMap,
        io,
        sync::{Arc, Mutex},
    };

    struct MemoryStore(Mutex<BTreeMap<String, Value>>);

    impl PreferenceStore for MemoryStore {
        fn load(&self) -> io::Result<BTreeMap<String, Value>> {
            Ok(self.0.lock().unwrap().clone())
        }

        fn apply(&self, entries: Vec<(String, Option<Value>)>) -> io::Result<()> {
            let mut values = self.0.lock().unwrap();
            for (key, value) in entries {
                match value {
                    Some(value) => {
                        values.insert(key, value);
                    }
                    None => {
                        values.remove(&key);
                    }
                }
            }
            Ok(())
        }
    }

    fn prefs(values: BTreeMap<String, Value>) -> Prefs {
        Prefs::with_store(Arc::new(MemoryStore(Mutex::new(values))))
    }

    #[test]
    fn the_dialog_starts_standard_without_a_remembered_identity() {
        assert_eq!(default_identity(&prefs(BTreeMap::new())), "standard");
        let unknown = BTreeMap::from([(PREFERENCE.into(), Value::from("otherUser"))]);
        assert_eq!(default_identity(&prefs(unknown)), "standard");
    }

    #[test]
    fn the_current_users_last_identity_is_remembered_and_restored() {
        let mut current = prefs(BTreeMap::new());
        remember(&mut current, "administrator");
        assert_eq!(default_identity(&current), "administrator");
        remember(&mut current, "standard");
        assert_eq!(default_identity(&current), "standard");
    }

    #[test]
    fn other_identities_do_not_replace_the_remembered_identity() {
        let mut current = prefs(BTreeMap::from([(
            PREFERENCE.into(),
            Value::from("administrator"),
        )]));
        for identity in ["otherUser", "system", "trustedInstaller", ""] {
            remember(&mut current, identity);
        }
        assert_eq!(default_identity(&current), "administrator");
    }
}
