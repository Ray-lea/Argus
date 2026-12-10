use std::collections::HashMap;

use argus_core::ProcessRow;
use argus_core::sessions::LogonSession;
use serde_json::Value;

use crate::collation;

/// The `section` of a user group's heading.
pub const USER_SECTION: &str = "user";
/// The preference that groups the process list by user (`UserGrouping`).
pub const USER_GROUPING: &str = "groupByUser";
/// The preference listing the folded user groups.
pub const USER_FOLDS: &str = "collapsedUsers";

/// When the process list is grouped by user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserGrouping {
    /// While more than one user is signed in; the choice until one is saved.
    Auto,
    On,
    Off,
}

impl UserGrouping {
    pub const ALL: [Self; 3] = [Self::Auto, Self::On, Self::Off];

    pub fn parse(value: &Value) -> Self {
        match value.as_str() {
            Some("on") => Self::On,
            Some("off") => Self::Off,
            _ => Self::Auto,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::On => "on",
            Self::Off => "off",
        }
    }

    /// Whether the list is grouped while `users` users are signed in. With no
    /// session known there is nobody to group by.
    pub fn groups(self, users: usize) -> bool {
        match self {
            Self::Auto => users > 1,
            Self::On => users > 0,
            Self::Off => false,
        }
    }
}

/// What a user group's heading shows besides its name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserHeading {
    /// The sessions nobody is signed in to: session 0 with the services, and
    /// a session at the sign-in screen.
    pub system: bool,
    /// The user of the session the interface runs in.
    pub current: bool,
    /// Signed in, with no display or remote client attached to any session.
    pub disconnected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserGroup {
    /// Stable across samples and restarts: `user:<domain>\<name>` in
    /// lowercase, or `system`.
    pub id: String,
    /// The account name, after its domain where another user has the same
    /// name; empty for the system's group.
    pub name: String,
    pub heading: UserHeading,
}

/// The users signed in to the snapshot's sessions, as the groups of the
/// process list: a process belongs to the user of its session, and to the
/// system where nobody is signed in to that session. The user of the
/// interface's own session comes first, the others follow by name, the
/// system's group is last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserGroups {
    pub(super) groups: Vec<UserGroup>,
    /// The group of each signed-in session in deterministic order.
    sessions: Vec<(u32, usize)>,
    /// O(1) session lookup for large RDS / Terminal Server process lists.
    session_map: HashMap<u32, usize>,
}

impl UserGroups {
    pub fn new(sessions: &[LogonSession]) -> Self {
        struct User<'a> {
            id: String,
            name: &'a str,
            domain: &'a str,
            heading: UserHeading,
            sessions: Vec<u32>,
        }
        let mut users: Vec<User> = Vec::new();
        let mut by_id: HashMap<String, usize> = HashMap::new();
        for session in sessions {
            if session.user.is_empty() {
                continue;
            }
            let name = session.user.as_ref();
            let domain = session.domain.as_ref();
            // Account names compare without case.
            let key = format!("user:{}\\{}", domain.to_lowercase(), name.to_lowercase());
            let index = *by_id.entry(key.clone()).or_insert_with(|| {
                let idx = users.len();
                users.push(User {
                    id: key,
                    name,
                    domain,
                    heading: UserHeading {
                        disconnected: true,
                        ..Default::default()
                    },
                    sessions: Vec::new(),
                });
                idx
            });
            let user = &mut users[index];
            user.heading.current |= session.current;
            user.heading.disconnected &= session.disconnected;
            user.sessions.push(session.id);
        }
        users.sort_by(|a, b| {
            b.heading
                .current
                .cmp(&a.heading.current)
                .then_with(|| collation::compare(a.name, b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut name_counts: HashMap<String, usize> = HashMap::with_capacity(users.len());
        for user in &users {
            *name_counts
                .entry(user.name.to_ascii_lowercase())
                .or_insert(0) += 1;
        }
        let mut groups = Vec::with_capacity(users.len() + 1);
        let mut by_session = Vec::new();
        let mut session_map = HashMap::with_capacity(sessions.len());
        for (index, user) in users.iter().enumerate() {
            let shared = name_counts
                .get(&user.name.to_ascii_lowercase())
                .is_some_and(|&count| count > 1);
            groups.push(UserGroup {
                id: user.id.clone(),
                name: if shared && !user.domain.is_empty() {
                    format!("{}\\{}", user.domain, user.name)
                } else {
                    user.name.to_owned()
                },
                heading: user.heading,
            });
            for &session in &user.sessions {
                by_session.push((session, index));
                session_map.entry(session).or_insert(index);
            }
        }
        groups.push(UserGroup {
            id: "system".into(),
            name: String::new(),
            heading: UserHeading {
                system: true,
                ..Default::default()
            },
        });
        Self {
            groups,
            sessions: by_session,
            session_map,
        }
    }

    /// The users to group the list by under `mode`, if it groups the list now.
    pub fn grouping(sessions: &[LogonSession], mode: UserGrouping) -> Option<Self> {
        if mode == UserGrouping::Off {
            return None;
        }
        let users = Self::new(sessions);
        mode.groups(users.users()).then_some(users)
    }

    /// How many users are signed in.
    pub fn users(&self) -> usize {
        self.groups.len() - 1
    }

    pub(super) fn group_of_session(&self, session: Option<u32>) -> usize {
        session
            .and_then(|session| self.session_map.get(&session).copied())
            .unwrap_or(self.groups.len() - 1)
    }

    pub(super) fn group_of(&self, process: &ProcessRow) -> usize {
        self.group_of_session(Some(process.session_id))
    }

    /// The id of the group a process belongs to.
    pub fn id_of(&self, process: &ProcessRow) -> &str {
        &self.groups[self.group_of(process)].id
    }

    /// The sessions the user of group `id` is signed in to; none for the
    /// system's group or an unknown one.
    pub fn sessions_of(&self, id: &str) -> Vec<u32> {
        let Some(group) = self.groups.iter().position(|group| group.id == id) else {
            return Vec::new();
        };
        self.sessions
            .iter()
            .filter(|(_, index)| *index == group)
            .map(|(session, _)| *session)
            .collect()
    }
}
