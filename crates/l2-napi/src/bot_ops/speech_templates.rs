//! Thin Node-API bindings for `l2_bot_ops_core::speech_templates`.

use std::collections::HashMap;

use l2_bot_ops_core::speech_templates::{self, TemplateEntry, CATALOG, VOICES};
use napi::bindgen_prelude::*;
use napi::JsObject;
use napi_derive::napi;

#[napi]
pub fn bot_speech_catalog(env: Env) -> Result<JsObject> {
    let mut out = env.create_object()?;
    for &(key, entries) in CATALOG {
        let mut arr = env.create_array_with_length(entries.len())?;
        for (idx, entry) in entries.iter().enumerate() {
            match entry {
                TemplateEntry::Plain(text) => {
                    arr.set_element(idx as u32, env.create_string(text)?)?;
                }
                TemplateEntry::Conditional { when, yes, no } => {
                    let mut obj = env.create_object()?;
                    obj.set_named_property("when", env.create_string(when)?)?;
                    obj.set_named_property("yes", env.create_string(yes)?)?;
                    obj.set_named_property("no", env.create_string(no)?)?;
                    arr.set_element(idx as u32, obj)?;
                }
            }
        }
        out.set_named_property(key, arr)?;
    }
    Ok(out)
}

#[napi]
pub fn bot_speech_voices(env: Env) -> Result<JsObject> {
    let mut out = env.create_object()?;
    for &(key, entries) in VOICES {
        if key == "local.death" {
            if let Ok(shared) = out.get_named_property::<JsObject>("global.death") {
                out.set_named_property(key, shared)?;
                continue;
            }
        }
        let mut arr = env.create_array_with_length(entries.len())?;
        for (idx, &(style, template)) in entries.iter().enumerate() {
            let mut pair = env.create_array_with_length(2)?;
            pair.set_element(0, env.create_string(style)?)?;
            pair.set_element(1, env.create_string(template)?)?;
            arr.set_element(idx as u32, pair)?;
        }
        out.set_named_property(key, arr)?;
    }
    Ok(out)
}

#[napi]
pub fn bot_speech_select_templates(
    key: String,
    flags: Option<HashMap<String, bool>>,
) -> Vec<String> {
    let empty_flags = HashMap::new();
    speech_templates::select_templates(&key, flags.as_ref().unwrap_or(&empty_flags))
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[napi]
pub fn bot_speech_render_templates(
    templates: Vec<String>,
    values: Option<HashMap<String, String>>,
) -> Vec<String> {
    let empty_values = HashMap::new();
    speech_templates::render_templates(&templates, values.as_ref().unwrap_or(&empty_values))
}

#[napi]
pub fn bot_speech_lines(
    key: String,
    values: Option<HashMap<String, String>>,
    flags: Option<HashMap<String, bool>>,
) -> Vec<String> {
    let empty_values = HashMap::new();
    let empty_flags = HashMap::new();
    speech_templates::lines(
        &key,
        values.as_ref().unwrap_or(&empty_values),
        flags.as_ref().unwrap_or(&empty_flags),
    )
}

#[napi]
pub fn bot_speech_line(
    key: String,
    values: Option<HashMap<String, String>>,
    flags: Option<HashMap<String, bool>>,
    roll: Option<f64>,
) -> String {
    let empty_values = HashMap::new();
    let empty_flags = HashMap::new();
    speech_templates::line(
        &key,
        values.as_ref().unwrap_or(&empty_values),
        flags.as_ref().unwrap_or(&empty_flags),
        roll.unwrap_or(f64::NAN),
    )
}
