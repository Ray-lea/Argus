//! What the startup list shows of an entry's `location`: where the entry is
//! kept and whom it starts for, each a column with a filter of its own. The
//! collector names both at once ("hklmRun32", "systemTask").

/// The kind of place `location` is, the choice the location filter offers
/// for it; empty for a location this version does not know.
pub fn source(location: &str) -> &'static str {
    match location {
        "hkcuRun" | "hklmRun" | "hklmRun32" => "registry",
        "userFolder" | "commonFolder" => "folder",
        "package" => "package",
        "userTask" | "commonTask" | "systemTask" | "otherTask" => "task",
        _ => "",
    }
}

/// The text of the location column: the place without whom it is for.
pub fn source_label(location: &str) -> Option<&'static str> {
    Some(match source(location) {
        // The same program may have an entry in both views of the registry.
        "registry" if location == "hklmRun32" => "startup.registry32",
        "registry" => "startup.locationFilter.registry",
        "folder" => "startup.locationFilter.folder",
        "package" => "startup.locationFilter.package",
        "task" => "startup.locationFilter.task",
        _ => return None,
    })
}

/// Whom an entry at `location` starts for, the choice the user filter offers
/// for it; empty for a location this version does not know. Every user is
/// "everyone": a column filter's "all" leaves the list whole.
pub fn user(location: &str) -> &'static str {
    match location {
        "hkcuRun" | "userFolder" | "package" | "userTask" => "current",
        "hklmRun" | "hklmRun32" | "commonFolder" | "commonTask" => "everyone",
        "systemTask" => "system",
        "otherTask" => "other",
        _ => "",
    }
}

/// The text of the user column.
pub fn user_label(location: &str) -> Option<&'static str> {
    Some(match user(location) {
        "current" => "startup.user.current",
        "everyone" => "startup.user.everyone",
        "system" => "startup.user.system",
        "other" => "startup.user.other",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{source, source_label, user, user_label};

    #[test]
    fn every_location_has_a_source_and_a_user() {
        for (location, kept, whose) in [
            ("hkcuRun", "registry", "current"),
            ("hklmRun", "registry", "everyone"),
            ("hklmRun32", "registry", "everyone"),
            ("userFolder", "folder", "current"),
            ("commonFolder", "folder", "everyone"),
            ("package", "package", "current"),
            ("userTask", "task", "current"),
            ("commonTask", "task", "everyone"),
            ("systemTask", "task", "system"),
            ("otherTask", "task", "other"),
        ] {
            assert_eq!(source(location), kept, "{location}");
            assert_eq!(user(location), whose, "{location}");
            assert!(source_label(location).is_some(), "{location}");
            assert!(user_label(location).is_some(), "{location}");
        }
    }

    #[test]
    fn the_32_bit_registry_keeps_a_text_of_its_own() {
        assert_eq!(source_label("hkcuRun"), source_label("hklmRun"));
        assert_ne!(source_label("hklmRun"), source_label("hklmRun32"));
    }

    #[test]
    fn an_unknown_location_has_neither() {
        for location in ["", "futurePlace"] {
            assert_eq!((source(location), user(location)), ("", ""));
            assert_eq!((source_label(location), user_label(location)), (None, None));
        }
    }
}
