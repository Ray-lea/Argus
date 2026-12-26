//! What the lists and the details pane say of a program file's digital
//! signature (`argus_core::signatures`).
//!
//! A signer is named only for a signature that verified: whom a broken or an
//! unproven one names is not known to be true.

use argus_core::i18n::text as label;
use argus_core::signatures::{Signature, State};
use argus_core::tr;

/// What the signature column holds for a file: the signer, or one of the
/// words below, which `column_text` puts into the interface's language.
pub fn column_value(signature: &Signature) -> Option<&str> {
    let state = signature.state;
    if state.verified() {
        Some(signature.signer.as_deref().unwrap_or(VERIFIED))
    } else if state.invalid() {
        Some(INVALID)
    } else {
        match state {
            State::Unsigned => Some(UNSIGNED),
            State::Unconfirmed => Some(UNCONFIRMED),
            _ => None,
        }
    }
}

const VERIFIED: &str = "verified";
const INVALID: &str = "invalid";
const UNSIGNED: &str = "unsigned";
const UNCONFIRMED: &str = "unconfirmed";

/// A value of the column as it shows.
pub fn column_text(value: &str) -> Option<String> {
    Some(match value {
        INVALID => label("processes.marks.invalid"),
        UNSIGNED => label("processes.marks.unsigned"),
        VERIFIED => label("details.signature.verified"),
        UNCONFIRMED => label("details.signature.unconfirmed"),
        _ => return None,
    })
}

/// Where a value of the column sorts: what deserves a look before the names
/// of the signers.
pub fn column_place(value: &str) -> usize {
    [INVALID, UNSIGNED, UNCONFIRMED]
        .iter()
        .position(|first| *first == value)
        .unwrap_or(3)
}

/// Why a signature does not hold; None for one that does or is not known to.
pub fn reason(state: State) -> Option<String> {
    Some(label(match state {
        State::Modified => "details.signature.modified",
        State::Untrusted => "details.signature.untrusted",
        State::Expired => "details.signature.expired",
        State::Invalid => "details.signature.damaged",
        _ => return None,
    }))
}

/// A signature as the details pane tells it.
#[derive(Debug, PartialEq, Eq)]
pub struct Described {
    pub text: String,
    /// Where the signature is, when not in the file itself.
    pub note: Option<String>,
    /// What it means: for a signature that was verified, what was checked.
    pub hint: Option<String>,
}

/// None for a file that nothing can be told about.
pub fn describe(signature: &Signature) -> Option<Described> {
    let signer = signature.signer.as_deref();
    let plain = |text| Described {
        text,
        note: None,
        hint: None,
    };
    Some(match signature.state {
        state @ (State::Embedded | State::Catalog) => Described {
            text: match signer {
                Some(signer) => tr!("details.signature.signed", signer = signer),
                None => label("details.signature.verified"),
            },
            note: (state == State::Catalog).then(|| label("details.signature.catalog")),
            hint: Some(label("details.signature.offline")),
        },
        State::Package => Described {
            text: match signer {
                Some(signer) => tr!("details.signature.packageOf", signer = signer),
                None => label("details.signature.package"),
            },
            note: Some(label("details.signature.installed")),
            hint: None,
        },
        State::Unsigned => Described {
            hint: Some(label("processes.marks.unsignedHint")),
            ..plain(label("processes.marks.unsigned"))
        },
        State::Unconfirmed => Described {
            hint: Some(label("details.signature.unconfirmedHint")),
            ..plain(label("details.signature.unconfirmed"))
        },
        state => plain(tr!("details.signature.invalid", reason = reason(state)?)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signature(state: State, signer: Option<&str>) -> Signature {
        Signature {
            state,
            signer: signer.map(Into::into),
        }
    }

    #[test]
    fn only_a_verified_signature_names_its_signer() {
        crate::catalog::register();
        let contoso = Some("Contoso Ltd.");
        for state in [State::Embedded, State::Catalog, State::Package] {
            let signed = signature(state, contoso);
            assert_eq!(column_value(&signed), contoso);
            assert!(describe(&signed).unwrap().text.contains("Contoso Ltd."));
            let unnamed = signature(state, None);
            assert!(column_text(column_value(&unnamed).unwrap()).is_some());
            assert!(describe(&unnamed).is_some());
        }
        for state in [
            State::Modified,
            State::Untrusted,
            State::Expired,
            State::Invalid,
            State::Unconfirmed,
        ] {
            let claimed = signature(state, contoso);
            let value = column_value(&claimed).unwrap();
            assert!(
                column_text(value).is_some(),
                "{value} is a word, not a name"
            );
            assert!(!describe(&claimed).unwrap().text.contains("Contoso"));
        }
        let unknown = signature(State::Unknown, contoso);
        assert_eq!(column_value(&unknown), None);
        assert_eq!(describe(&unknown), None);
        assert_eq!(column_text("Contoso Ltd."), None);
    }

    #[test]
    fn what_deserves_a_look_sorts_before_the_signers() {
        let place = |state| column_place(column_value(&signature(state, Some("Contoso"))).unwrap());
        assert!(place(State::Modified) < place(State::Unsigned));
        assert!(place(State::Unsigned) < place(State::Unconfirmed));
        assert!(place(State::Unconfirmed) < place(State::Embedded));
        assert_eq!(place(State::Expired), place(State::Modified));
        assert_eq!(place(State::Package), place(State::Embedded));
    }

    #[test]
    fn a_reason_is_given_for_every_signature_that_does_not_hold() {
        let mut reasons = Vec::new();
        for state in [
            State::Modified,
            State::Untrusted,
            State::Expired,
            State::Invalid,
        ] {
            assert!(state.invalid());
            reasons.push(reason(state).unwrap());
        }
        reasons.sort();
        reasons.dedup();
        assert_eq!(reasons.len(), 4);
        assert_eq!(reason(State::Unsigned), None);
        assert_eq!(reason(State::Unconfirmed), None);
    }
}
