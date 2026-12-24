//! Keeping processes to cores, as the interface asks for it, and what came of
//! it. Each process has a change of its own: taking one back gives each what
//! it had before.

use crate::app_command::HostActionError;
use argus_core::actions::{CoreChange, CoreLimits};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A change of one process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreEdit {
    pub pid: u32,
    pub create_time: i64,
    pub change: CoreChange,
    /// What takes it back; `None` when it is not known what the process was
    /// kept to.
    #[serde(default)]
    pub back: Option<CoreChange>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CoreRequest {
    /// The process, the group or the picked rows, as notices name them.
    pub name: String,
    /// They are rows picked together: notices count them.
    pub picked: bool,
    /// It takes an earlier request back.
    pub undo: bool,
    pub edits: Vec<CoreEdit>,
}

#[derive(Debug, Clone)]
pub struct CoreReply {
    pub request: CoreRequest,
    /// What each process is kept to now, in the order of the request.
    pub results: Vec<Result<CoreLimits, HostActionError>>,
}

impl CoreReply {
    /// Reads the answer of a `--test` `resolve`: the request, with `results`
    /// of `{ok, value}`.
    pub fn from_resolve(command: &str, mut value: Value) -> Result<Self, HostActionError> {
        #[derive(Deserialize)]
        struct Item {
            ok: bool,
            #[serde(default)]
            value: Value,
        }
        let invalid = |_| HostActionError::Message(argus_core::tr!("app.invalidRequest"));
        let items: Vec<Item> = serde_json::from_value(value["results"].take()).map_err(invalid)?;
        let request: CoreRequest = serde_json::from_value(value).map_err(invalid)?;
        let results = items
            .into_iter()
            .map(|item| {
                if item.ok {
                    serde_json::from_value(item.value).map(Ok).map_err(invalid)
                } else {
                    Ok(Err(HostActionError::from_resolve(command, item.value)))
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { request, results })
    }

    #[cfg(test)]
    pub fn into_value(self) -> Value {
        let mut value = serde_json::to_value(self.request).expect("serializable request");
        value["results"] = self
            .results
            .into_iter()
            .map(|result| {
                let ok = result.is_ok();
                let value = match result {
                    Ok(limits) => serde_json::to_value(limits).expect("serializable limits"),
                    Err(error) => error.to_value(),
                };
                serde_json::json!({ "ok": ok, "value": value })
            })
            .collect();
        value
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreEdit, CoreReply, CoreRequest};
    use crate::app_command::HostActionError;
    use argus_core::actions::{ActionError, CoreChange, CoreLimits, Processors};

    #[test]
    fn an_answer_reads_back_as_it_was_written() {
        let kept = CoreLimits {
            sets: Processors::of_group(0, 0b11),
            ..Default::default()
        };
        let change = CoreChange {
            sets: Some(kept.sets.clone()),
            affinity: None,
        };
        let edit = |pid, back| CoreEdit {
            pid,
            create_time: 7,
            change: change.clone(),
            back,
        };
        let lifted = CoreChange {
            sets: Some(Processors::default()),
            affinity: None,
        };
        let request = CoreRequest {
            name: "contoso.exe".into(),
            picked: true,
            undo: false,
            edits: vec![edit(4, Some(lifted)), edit(8, None)],
        };
        let written = CoreReply {
            request: request.clone(),
            results: vec![
                Ok(kept.clone()),
                Err(HostActionError::Action(ActionError::AccessDenied)),
            ],
        }
        .into_value();
        let read = CoreReply::from_resolve("set_cores", written).unwrap();
        assert_eq!(read.request, request);
        assert_eq!(read.results[0].as_ref().unwrap(), &kept);
        assert_eq!(read.results[1].as_ref().unwrap_err().kind(), "accessDenied");
        assert!(CoreReply::from_resolve("set_cores", serde_json::json!({"results": 3})).is_err());
    }
}
