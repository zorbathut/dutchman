//! The model-history rows the Onshape bundle reader keeps in the `onshape` namespace of the
//! document's native records. The design layer has no home for them, so the reader states them
//! there, and the JSON view of the document (`ir_wire::to_value`) reads them back as model rows.

use dutchman_core::Model;
use serde_json::Value;

/// The rows of one Onshape history arena (`features`, `sketches`, `parameters`, ...), as the
/// history mappers read them. Empty for a model no Onshape bundle made.
pub(crate) fn rows(model: &Model, arena: &str) -> Vec<Value> {
    model
        .ir
        .native
        .namespace_any("onshape")
        .and_then(|namespace| {
            namespace
                .arenas()
                .iter()
                .find(|(name, _)| name.as_str() == arena)
        })
        .map(|(_, records)| {
            records
                .iter()
                .filter_map(|record| {
                    let mut row = serde_json::to_value(record).ok()?;
                    if let Some(fields) = row.as_object_mut() {
                        if let Some(id) = fields.remove("dutchman_history_id") {
                            fields.insert("id".into(), id);
                        }
                    }
                    Some(row)
                })
                .collect()
        })
        .unwrap_or_default()
}
