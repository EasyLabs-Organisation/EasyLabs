//! Frozen trainable tensors: no step changes them, the optimizer neither sees them nor
//! keeps state for them, and a checkpoint continues only a session with the same tensors
//! frozen.

use super::BurnSession;
use crate::error::ParameterError;
use easylabs_ir::fingerprint_json;
use serde_json::{Value, json};
use std::collections::BTreeSet;

impl BurnSession {
    /// Freezes the trainable tensors called `names`, before the first step. A name the
    /// model does not have is refused, and nothing is frozen then.
    pub(super) fn freeze_named(&mut self, names: &[String]) -> Result<(), ParameterError> {
        if self.steps_done > 0 {
            return Err(ParameterError::Started {
                action: "freezing a trainable tensor",
                steps_done: self.steps_done,
            });
        }
        let positions = names
            .iter()
            .map(|name| {
                self.parameters
                    .iter()
                    .position(|parameter| parameter.name == *name)
                    .ok_or_else(|| ParameterError::UnknownParameter { name: name.clone() })
            })
            .collect::<Result<Vec<usize>, _>>()?;
        for position in positions {
            self.parameters[position].frozen = true;
        }
        self.renew_fingerprint();
        Ok(())
    }

    /// Sets the identity a checkpoint has to match from the request, the frozen tensors,
    /// the adapter and the run on preference pairs.
    pub(super) fn renew_fingerprint(&mut self) {
        self.fingerprint = self.identity_of(&self.request_fingerprint, &self.model_identity);
    }

    /// The identity a checkpoint of the request with the identity `request` and the model
    /// with the identity `model` would carry: with the frozen tensors, the adapter and the
    /// run on preference pairs of this session, whose start is bound to the model.
    pub(super) fn identity_of(&self, request: &str, model: &str) -> String {
        let frozen = self
            .parameters
            .iter()
            .filter(|parameter| parameter.frozen)
            .map(|parameter| parameter.name.as_str());
        let adapter = self
            .adapter
            .as_ref()
            .map(|adapter| adapter.identity(&self.parameters));
        let preference = self.preference.as_ref().map(|run| run.identity_with(model));
        identity(request, frozen, adapter, preference)
    }
}

/// The identity a checkpoint has to match: that of the request if nothing is frozen, there
/// is no adapter and no run on preference pairs, so that checkpoints of plain sessions stay
/// as they were; otherwise that of the request together with the names of the frozen
/// tensors and, if there is one, the identity of the adapter and of the run on preference
/// pairs. Without the latter, the identity is the one it was before such runs existed.
pub(super) fn identity<'a>(
    request: &str,
    frozen: impl Iterator<Item = &'a str>,
    adapter: Option<Value>,
    preference: Option<Value>,
) -> String {
    let frozen: BTreeSet<&str> = frozen.collect();
    let mut identity = match adapter {
        None if frozen.is_empty() && preference.is_none() => return request.to_owned(),
        None => json!({ "request": request, "frozen": frozen }),
        Some(adapter) => json!({
            "request": request,
            "frozen": frozen,
            "adapter": adapter,
        }),
    };
    if let (Some(preference), Some(object)) = (preference, identity.as_object_mut()) {
        object.insert("preference".to_owned(), preference);
    }
    fingerprint_json(&identity)
}

#[cfg(test)]
mod tests {
    use super::identity;
    use serde_json::json;

    #[test]
    fn the_identity_names_the_frozen_tensors_in_any_order() {
        let request = "abc";
        assert_eq!(identity(request, [].into_iter(), None, None), request);
        let one = identity(request, ["a/w", "b/w"].into_iter(), None, None);
        assert_ne!(one, request);
        assert_eq!(
            one,
            identity(request, ["b/w", "a/w", "a/w"].into_iter(), None, None)
        );
        assert_ne!(one, identity(request, ["a/w"].into_iter(), None, None));
        assert_ne!(one, identity("abd", ["a/w", "b/w"].into_iter(), None, None));
    }

    #[test]
    fn the_identity_names_the_adapter() {
        let request = "abc";
        let frozen = || ["a/w", "b/w"].into_iter();
        let plain = identity(request, frozen(), None, None);
        let adapted = identity(request, frozen(), Some(json!({ "rank": 1 })), None);
        assert_ne!(adapted, plain);
        assert_ne!(
            adapted,
            identity(request, frozen(), Some(json!({ "rank": 2 })), None)
        );
        assert_eq!(
            adapted,
            identity(request, frozen(), Some(json!({ "rank": 1 })), None)
        );
    }

    #[test]
    fn the_identity_names_the_run_on_preference_pairs() {
        let request = "abc";
        let run = |start: &str| Some(json!({ "beta": 1, "start": start }));
        let adapter = || Some(json!({ "rank": 1 }));
        let none = || [].into_iter();
        let preferring = identity(request, none(), None, run("s"));
        assert_ne!(preferring, request);
        assert_eq!(preferring, identity(request, none(), None, run("s")));
        assert_ne!(preferring, identity(request, none(), None, run("t")));
        let frozen = || ["a/w"].into_iter();
        let both = identity(request, frozen(), adapter(), run("s"));
        assert_ne!(both, identity(request, frozen(), adapter(), None));
        assert_ne!(both, identity(request, frozen(), None, run("s")));
        assert_ne!(
            identity(request, frozen(), None, run("s")),
            identity(request, frozen(), None, None)
        );
    }
}
