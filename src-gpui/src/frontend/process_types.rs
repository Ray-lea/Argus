//! Grouping the process list by Task Manager's categories: the preference
//! and its setting (`model::TypeGrouping`).
use super::*;
use model::TypeGrouping;

impl Desktop {
    /// The saved `groupByType` choice; automatic until one is saved.
    pub(in crate::frontend) fn type_grouping(&self) -> TypeGrouping {
        TypeGrouping::parse(&self.prefs.get(model::TYPE_GROUPING, Value::Null))
    }

    /// The setting's choice: automatic, always or never.
    pub(in crate::frontend) fn type_grouping_setting(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.type_grouping();
        self.select(
            "settings-group-by-type",
            label("settings.typeGroups.title"),
            TypeGrouping::ALL
                .iter()
                .map(|mode| label(&format!("settings.typeGroups.{}", mode.key())))
                .collect(),
            TypeGrouping::ALL.iter().position(|mode| *mode == current),
            false,
            move |this, index, window, cx| {
                this.preference(
                    model::TYPE_GROUPING,
                    json!(TypeGrouping::ALL[index].key()),
                    window,
                    cx,
                );
            },
            cx,
        )
    }
}
