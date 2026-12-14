//! Thin, worker-safe Node-API adapter for `l2_bot_policy_core::name_gen`.

use l2_bot_policy_core::name_gen::{self, BotNameBase};
use napi_derive::napi;

#[napi(object)]
pub struct BotNameBaseInput {
    pub class_id: Option<f64>,
    pub race_is_dwarf: Option<bool>,
    pub role_lower: Option<String>,
    pub service_crafter: Option<bool>,
}

fn to_core_base(input: &Option<BotNameBaseInput>) -> Option<BotNameBase<'_>> {
    input.as_ref().map(|b| BotNameBase {
        class_id: b.class_id.unwrap_or(f64::NAN),
        race_is_dwarf: b.race_is_dwarf.unwrap_or(false),
        role_lower: b.role_lower.as_deref().unwrap_or(""),
        service_crafter: b.service_crafter.unwrap_or(false),
    })
}

#[napi]
pub fn bot_name_for(index: f64, base: Option<BotNameBaseInput>) -> String {
    let core_base = to_core_base(&base);
    name_gen::name_for(index, core_base.as_ref())
}

#[napi]
pub fn bot_name_pool_key_for(index: f64, base: Option<BotNameBaseInput>) -> String {
    let core_base = to_core_base(&base);
    name_gen::pool_key_for(index, core_base.as_ref()).to_owned()
}

#[napi]
pub fn bot_name_resolve_category(
    base: Option<BotNameBaseInput>,
    seed: Option<f64>,
) -> Option<String> {
    let core_base = to_core_base(&base);
    name_gen::resolve_category(core_base.as_ref(), seed.unwrap_or(0.0)).map(str::to_owned)
}
