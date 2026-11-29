//! Identify and rename assets using local VLM (Vision-Language Model).
//!
//! Chunk C8 specifications:
//! - Render thumbnails and send to local VLM in batches of 8 with JSON schema:
//!   `[{id, name(snake_case), category: character|prop|background|vehicle|animal|effect|other, view: front|side|back|3q|na, tags:[..]}]`.
//! - Review dialog listing old name -> new name with checkboxes applied in one undoable edit.
//! - Tags stored on assets (`Symbol::tags`, `Asset::tags`).

use serde::{Deserialize, Serialize};
use buzz_scene::{Scene, SymbolId};

use crate::llm::{Llm, LlmError};

/// Category classification of an asset or symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetCategory {
    Character,
    Prop,
    Background,
    Vehicle,
    Animal,
    Effect,
    Other,
}

impl AssetCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Character => "character",
            Self::Prop => "prop",
            Self::Background => "background",
            Self::Vehicle => "vehicle",
            Self::Animal => "animal",
            Self::Effect => "effect",
            Self::Other => "other",
        }
    }
}

/// Perspective view angle of an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetView {
    Front,
    Side,
    Back,
    #[serde(rename = "3q")]
    ThreeQuarter,
    #[serde(rename = "na")]
    Na,
}

impl AssetView {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Side => "side",
            Self::Back => "back",
            Self::ThreeQuarter => "3q",
            Self::Na => "na",
        }
    }
}

/// Schema-matching output of VLM for a single asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentifiedAsset {
    /// Identifier corresponding to the input thumbnail ID.
    pub id: String,
    /// Semantic, descriptive name in snake_case.
    pub name: String,
    pub category: AssetCategory,
    pub view: AssetView,
    pub tags: Vec<String>,
}

/// Input thumbnail for identification.
#[derive(Debug, Clone)]
pub struct AssetThumbnailItem {
    pub id: String,
    pub old_name: String,
    pub png_bytes: Vec<u8>,
}

/// Review item presented to user in the rename dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct RenameProposal {
    pub id: String,
    pub old_name: String,
    pub new_name: String,
    pub category: AssetCategory,
    pub view: AssetView,
    pub tags: Vec<String>,
    pub selected: bool,
}

/// Returns the strict JSON schema required for VLM asset identification.
pub fn asset_identification_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string" },
                "category": {
                    "type": "string",
                    "enum": ["character", "prop", "background", "vehicle", "animal", "effect", "other"]
                },
                "view": {
                    "type": "string",
                    "enum": ["front", "side", "back", "3q", "na"]
                },
                "tags": {
                    "type": "array",
                    "items": { "type": "string" }
                }
            },
            "required": ["id", "name", "category", "view", "tags"],
            "additionalProperties": false
        }
    })
}

/// Identifies a single batch of up to 8 asset thumbnails using a local VLM.
pub fn identify_batch(
    llm: &impl Llm,
    model: &str,
    batch: &[AssetThumbnailItem],
) -> Result<Vec<IdentifiedAsset>, LlmError> {
    if batch.is_empty() {
        return Ok(Vec::new());
    }
    assert!(batch.len() <= 8, "Batch size must be at most 8");

    let system_prompt = "You are a professional 2D animation asset cataloguer. \
Identify the objects, characters, or scenery shown in the provided image thumbnails. \
Return a JSON array containing an entry for each thumbnail with: \
- id: the exact ID corresponding to the image index \
- name: a concise, descriptive snake_case name (e.g. 'hero_sword_side', 'old_oak_tree', 'warrior_head_front') \
- category: one of character, prop, background, vehicle, animal, effect, other \
- view: one of front, side, back, 3q, na \
- tags: a list of 2-5 relevant keyword tags.";

    let mut user_prompt = String::from("Analyze the following images in sequence:\n");
    for (idx, item) in batch.iter().enumerate() {
        user_prompt.push_str(&format!(
            "Image {}: id='{}', current_name='{}'\n",
            idx + 1,
            item.id,
            item.old_name
        ));
    }
    user_prompt.push_str("\nOutput a valid JSON array according to the schema.");

    let images_refs: Vec<&[u8]> = batch.iter().map(|item| item.png_bytes.as_slice()).collect();
    let schema = asset_identification_schema();

    let identified: Vec<IdentifiedAsset> = llm.chat_json(
        model,
        system_prompt,
        &user_prompt,
        &images_refs,
        schema,
    )?;

    Ok(identified)
}

/// Identifies all given assets by splitting into batches of 8 and querying the VLM.
pub fn identify_all_assets(
    llm: &impl Llm,
    model: &str,
    items: &[AssetThumbnailItem],
    mut progress_callback: impl FnMut(usize, usize),
) -> Result<Vec<RenameProposal>, LlmError> {
    let mut proposals = Vec::with_capacity(items.len());
    let total = items.len();
    let mut processed = 0;

    for chunk in items.chunks(8) {
        match identify_batch(llm, model, chunk) {
            Ok(identified_list) => {
                for item in chunk {
                    if let Some(identified) = identified_list.iter().find(|id_res| id_res.id == item.id) {
                        proposals.push(RenameProposal {
                            id: item.id.clone(),
                            old_name: item.old_name.clone(),
                            new_name: identified.name.clone(),
                            category: identified.category,
                            view: identified.view,
                            tags: identified.tags.clone(),
                            selected: true,
                        });
                    } else {
                        // Fallback: keep old name
                        proposals.push(RenameProposal {
                            id: item.id.clone(),
                            old_name: item.old_name.clone(),
                            new_name: item.old_name.clone(),
                            category: AssetCategory::Other,
                            view: AssetView::Na,
                            tags: Vec::new(),
                            selected: false,
                        });
                    }
                }
            }
            Err(e) => {
                tracing::warn!("Batch identification failed: {e}; falling back for batch");
                for item in chunk {
                    proposals.push(RenameProposal {
                        id: item.id.clone(),
                        old_name: item.old_name.clone(),
                        new_name: item.old_name.clone(),
                        category: AssetCategory::Other,
                        view: AssetView::Na,
                        tags: Vec::new(),
                        selected: false,
                    });
                }
            }
        }
        processed += chunk.len();
        progress_callback(processed, total);
    }

    Ok(proposals)
}

/// Applies rename proposals to symbols in a scene library in one operation.
///
/// New names are made unique against the library first — "tree", "tree 2",
/// and so on — so two symbols the VLM described alike do not collide into one
/// name, and a suggested name does not silently steal another symbol's.
///
/// Returns the count of renamed symbols.
pub fn apply_renames_to_scene(scene: &mut Scene, proposals: &[RenameProposal]) -> usize {
    let mut changed = 0;
    let mut taken: std::collections::HashSet<String> =
        scene.library().iter().map(|s| s.name.clone()).collect();

    for prop in proposals {
        if !prop.selected {
            continue;
        }
        let Ok(sym_num) = prop.id.parse::<u64>() else {
            continue;
        };
        let sym_id = SymbolId(sym_num);

        // The symbol's own current name does not count against itself — it is
        // about to be replaced, not kept alongside the new one.
        taken.remove(&prop.old_name);
        let unique_name = unique_name(&prop.new_name, &taken);

        let updated = scene.library_mut().update(sym_id, |sym| {
            sym.name = unique_name.clone();
            for t in &prop.tags {
                if !sym.tags.contains(t) {
                    sym.tags.push(t.clone());
                }
            }
        });
        if updated {
            taken.insert(unique_name);
            changed += 1;
        } else {
            // Nothing actually changed — the old name is still the one in use.
            taken.insert(prop.old_name.clone());
        }
    }
    changed
}

/// `name`, or `name 2`, `name 3`, … — whichever is not already in `taken`.
fn unique_name(name: &str, taken: &std::collections::HashSet<String>) -> String {
    if !taken.contains(name) {
        return name.to_string();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{name} {n}");
        if !taken.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_scene::SymbolKind;
    use std::collections::HashSet;

    /// A canned model: returns the given JSON for every call (or an error),
    /// recording how many calls were made. No network, no inference.
    struct Canned {
        reply: Option<serde_json::Value>,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl Llm for Canned {
        fn chat_json<T: serde::de::DeserializeOwned>(
            &self,
            _model: &str,
            _system: &str,
            _user: &str,
            _images: &[&[u8]],
            _schema: serde_json::Value,
        ) -> Result<T, LlmError> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            match &self.reply {
                Some(v) => serde_json::from_value(v.clone())
                    .map_err(|e| LlmError::InvalidJson { raw: v.to_string(), error: e.to_string() }),
                None => Err(LlmError::Connection("down".into())),
            }
        }

        fn embed(&self, _model: &str, _texts: &[&str]) -> Result<Vec<Vec<f32>>, LlmError> {
            Ok(Vec::new())
        }
    }

    fn item(id: &str, old: &str) -> AssetThumbnailItem {
        AssetThumbnailItem { id: id.into(), old_name: old.into(), png_bytes: vec![0] }
    }

    /// Pins the serde wire names of category and view, which the model's JSON
    /// schema promises: a mismatch would make every reply fail to parse.
    #[test]
    fn category_and_view_use_the_schema_wire_names() {
        let got: IdentifiedAsset = serde_json::from_str(
            r#"{"id":"1","name":"x","category":"vehicle","view":"3q","tags":["a"]}"#,
        )
        .unwrap();
        assert_eq!(got.category, AssetCategory::Vehicle);
        assert_eq!(got.view, AssetView::ThreeQuarter);
        let na: AssetView = serde_json::from_str("\"na\"").unwrap();
        assert_eq!(na.as_str(), "na");
        // as_str and the schema's enum agree.
        let schema = asset_identification_schema();
        let cats: Vec<String> = schema["items"]["properties"]["category"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        for c in [
            AssetCategory::Character,
            AssetCategory::Prop,
            AssetCategory::Background,
            AssetCategory::Vehicle,
            AssetCategory::Animal,
            AssetCategory::Effect,
            AssetCategory::Other,
        ] {
            assert!(cats.contains(&c.as_str().to_string()), "{c:?}");
        }
    }

    /// Pins the name de-duplication: a free name is kept, a taken one gets the
    /// lowest free " N" suffix starting at 2.
    #[test]
    fn unique_name_appends_the_lowest_free_suffix() {
        let mut taken: HashSet<String> = HashSet::new();
        assert_eq!(unique_name("tree", &taken), "tree");
        taken.insert("tree".into());
        assert_eq!(unique_name("tree", &taken), "tree 2");
        taken.insert("tree 2".into());
        taken.insert("tree 4".into());
        assert_eq!(unique_name("tree", &taken), "tree 3");
    }

    /// Pins batching: ids missing from the model's reply come back as
    /// unselected "keep the old name" proposals, so nothing is renamed blindly.
    #[test]
    fn missing_replies_fall_back_to_unselected_old_names() {
        let llm = Canned {
            reply: Some(serde_json::json!([
                {"id":"1","name":"hero_front","category":"character","view":"front","tags":["hero"]}
            ])),
            calls: Default::default(),
        };
        let items = vec![item("1", "Symbol 1"), item("2", "Symbol 2")];
        let mut seen = Vec::new();
        let out = identify_all_assets(&llm, "m", &items, |d, t| seen.push((d, t))).unwrap();
        assert_eq!(out.len(), 2);
        assert!(out[0].selected && out[0].new_name == "hero_front");
        assert!(!out[1].selected && out[1].new_name == "Symbol 2");
        assert_eq!(out[1].category, AssetCategory::Other);
        assert_eq!(seen, vec![(2, 2)]);
    }

    /// Pins that more than eight items are split into batches of eight with
    /// progress reported after each, matching the model's batch limit.
    #[test]
    fn items_are_chunked_by_eight_with_progress() {
        let llm = Canned { reply: Some(serde_json::json!([])), calls: Default::default() };
        let items: Vec<_> = (0..19).map(|i| item(&i.to_string(), "n")).collect();
        let mut seen = Vec::new();
        let out = identify_all_assets(&llm, "m", &items, |d, t| seen.push((d, t))).unwrap();
        assert_eq!(out.len(), 19);
        assert_eq!(llm.calls.load(std::sync::atomic::Ordering::SeqCst), 3);
        assert_eq!(seen, vec![(8, 19), (16, 19), (19, 19)]);
    }

    /// Pins that a failing model never aborts the run: the batch falls back to
    /// unselected proposals with the old names.
    #[test]
    fn a_failing_model_yields_unselected_fallbacks() {
        let llm = Canned { reply: None, calls: Default::default() };
        let out = identify_all_assets(&llm, "m", &[item("7", "old")], |_, _| {}).unwrap();
        assert_eq!(out.len(), 1);
        assert!(!out[0].selected);
        assert_eq!(out[0].new_name, "old");
    }

    /// Pins that an empty batch makes no model call at all.
    #[test]
    fn an_empty_batch_makes_no_call() {
        let llm = Canned { reply: None, calls: Default::default() };
        assert!(identify_batch(&llm, "m", &[]).unwrap().is_empty());
        assert_eq!(llm.calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    fn proposal(id: String, old: &str, new: &str, selected: bool, tags: &[&str]) -> RenameProposal {
        RenameProposal {
            id,
            old_name: old.into(),
            new_name: new.into(),
            category: AssetCategory::Prop,
            view: AssetView::Na,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            selected,
        }
    }

    /// Pins applying renames: only selected, parseable ids are renamed; names
    /// stay unique in the library; tags are merged without duplicates.
    #[test]
    fn applying_renames_keeps_names_unique_and_merges_tags() {
        let mut scene = Scene::default();
        let a = scene.add_symbol("Alpha", SymbolKind::Graphic, None);
        let b = scene.add_symbol("Beta", SymbolKind::Graphic, None);
        let c = scene.add_symbol("Gamma", SymbolKind::Graphic, None);
        scene.library_mut().update(a, |s| s.tags.push("old".into()));
        let proposals = vec![
            proposal(a.0.to_string(), "Alpha", "sword", true, &["old", "steel"]),
            proposal(b.0.to_string(), "Beta", "sword", true, &[]),
            proposal(c.0.to_string(), "Gamma", "ignored", false, &[]),
            proposal("not-a-number".into(), "x", "y", true, &[]),
            proposal("999999".into(), "ghost", "z", true, &[]),
        ];
        let n = apply_renames_to_scene(&mut scene, &proposals);
        assert_eq!(n, 2);
        assert_eq!(scene.library().get(a).unwrap().name, "sword");
        assert_eq!(scene.library().get(b).unwrap().name, "sword 2");
        assert_eq!(scene.library().get(c).unwrap().name, "Gamma");
        assert_eq!(scene.library().get(a).unwrap().tags, vec!["old", "steel"]);
    }

    /// Pins that a symbol may be renamed to the name it already had (its own
    /// old name is freed first), instead of being suffixed " 2".
    #[test]
    fn renaming_to_its_own_name_does_not_suffix() {
        let mut scene = Scene::default();
        let a = scene.add_symbol("Alpha", SymbolKind::Graphic, None);
        let n = apply_renames_to_scene(&mut scene, &[proposal(a.0.to_string(), "Alpha", "Alpha", true, &[])]);
        assert_eq!(n, 1);
        assert_eq!(scene.library().get(a).unwrap().name, "Alpha");
    }
}
