//! A save that edits a Profile's Levels says how many running Downloads the edit rules out
//! (#2777); the engine judges them again at its next poll.

use bowerbird_config::{ItemNote, Joint, JointCheck, JointSave, SaveNote};
use bowerbird_core::id::ProfileId;
use bowerbird_core::{ConfigKind, Profile};
use bowerbird_engine::Engine;

pub(crate) fn joint_check(engine: Engine) -> JointCheck {
    std::sync::Arc::new(move |save: JointSave| {
        let engine = engine.clone();
        Box::pin(async move {
            let mut joint = Joint::default();
            for change in save.changes {
                if change.kind != Profile::KEY {
                    continue;
                }
                // A delete, or an item its own check refuses.
                let Some(Ok(edited)) = change.item.map(serde_json::from_value::<Profile>) else {
                    continue;
                };
                let id = ProfileId::from(change.id.clone());
                let ruled_out = engine.ruled_out_by_edit(&id, &edited).await?;
                if ruled_out > 0 {
                    joint.notes.push(ItemNote {
                        kind: change.kind,
                        id: change.id,
                        note: SaveNote {
                            ruled_out,
                            ..SaveNote::default()
                        },
                    });
                }
            }
            Ok(joint)
        })
    })
}
