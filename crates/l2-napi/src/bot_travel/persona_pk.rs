//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_travel_core::persona_pk`.

use l2_bot_travel_core::persona_pk::{
    self, BotPersonaRecord, Inclinations, PkAnchor, PkBotDataPatch, PkEncounter, PkProfile,
    Talents, Traits, PRIMARY_DRIVES, TYPE_COUNT,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

#[napi(object)]
pub struct JsTraits {
    pub sociability: f64,
    pub commitment: f64,
    pub caution: f64,
    pub ambition: f64,
    pub assertiveness: f64,
    pub empathy: f64,
    pub resilience: f64,
}

#[napi(object)]
pub struct JsInclinations {
    pub pvp: f64,
    pub justice: f64,
    pub speculation: f64,
}

#[napi(object)]
pub struct JsTalents {
    pub offense: f64,
    pub defence: f64,
    pub support: f64,
}

#[napi(object)]
pub struct JsPersonaTypeEntry {
    pub id: String,
    pub drive: String,
    pub share: f64,
    pub circle: Vec<String>,
    pub traits: JsTraits,
    pub inclinations: JsInclinations,
}

#[napi(object)]
pub struct JsClassFamilyEntry {
    pub class_id: u32,
    pub families: Vec<String>,
}

#[napi(object)]
pub struct JsPersonaTypesCatalog {
    pub traits: Vec<String>,
    pub inclinations: Vec<String>,
    pub type_ids: Vec<String>,
    pub types: Vec<JsPersonaTypeEntry>,
    pub class_families: Vec<JsClassFamilyEntry>,
}

#[napi(object)]
pub struct JsBotPersona {
    pub character_id: f64,
    pub version: u32,
    pub seed: String,
    pub primary_drive: String,
    pub archetype: String,
    pub traits: JsTraits,
    pub inclinations: JsInclinations,
    pub text_card: String,
    pub talents: JsTalents,
    pub understanding: f64,
    pub dialogue_voice: String,
}

#[napi(object)]
pub struct JsNormalizedBotPersona {
    pub character_id: f64,
    pub version: u32,
    pub seed: String,
    pub primary_drive: String,
    pub archetype: String,
    pub traits: JsTraits,
    pub inclinations: JsInclinations,
    pub text_card: String,
    pub talents: JsTalents,
    pub understanding: f64,
    pub dialogue_voice: String,
    pub created_at: f64,
    pub updated_at: f64,
}

#[napi(object)]
pub struct JsPkAnchor {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsPkEncounter {
    pub id: String,
    pub name: String,
    pub anchor: Option<JsPkAnchor>,
    pub activation_radius: u32,
    pub patrol_radius: u32,
    pub target_min_level: u32,
    pub target_max_level: u32,
}

#[napi(object)]
pub struct JsPkBotSpec {
    pub name: String,
    pub username: String,
    pub race: u32,
    pub class_id: u32,
    pub sex: u32,
    pub level: u32,
    pub karma: u32,
    pub pk: u32,
    pub encounter_id: String,
    pub dynamic_starter: Option<bool>,
}

#[napi(object)]
pub struct JsPkCatalog {
    pub encounters: Vec<JsPkEncounter>,
    pub pk_bots: Vec<JsPkBotSpec>,
}

#[napi(object)]
pub struct JsPkProfile {
    pub id: String,
    pub name: String,
    pub anchor: Option<JsPkAnchor>,
    pub activation_radius: u32,
    pub patrol_radius: u32,
    pub target_min_level: u32,
    pub target_max_level: u32,
    pub level: f64,
    pub encounter_id: String,
}

#[napi(object)]
pub struct JsPkBotDataPatch {
    pub plan: String,
    pub full_newbie_blessing: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub home_region: String,
    pub visitor: bool,
    pub pk_profile: JsPkProfile,
}

#[napi(object)]
pub struct JsPkMaterializedBot {
    pub name: String,
    pub username: String,
    pub race: u32,
    pub class_id: u32,
    pub sex: u32,
    pub level: u32,
    pub karma: u32,
    pub pk: u32,
    pub encounter_id: String,
    pub dynamic_starter: Option<bool>,
    pub plan: String,
    pub full_newbie_blessing: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub home_region: String,
    pub visitor: bool,
    pub pk_profile: JsPkProfile,
}

fn traits_to_js(t: &Traits) -> JsTraits {
    JsTraits {
        sociability: t.sociability,
        commitment: t.commitment,
        caution: t.caution,
        ambition: t.ambition,
        assertiveness: t.assertiveness,
        empathy: t.empathy,
        resilience: t.resilience,
    }
}

fn inclinations_to_js(i: &Inclinations) -> JsInclinations {
    JsInclinations {
        pvp: i.pvp,
        justice: i.justice,
        speculation: i.speculation,
    }
}

fn talents_to_js(t: &Talents) -> JsTalents {
    JsTalents {
        offense: t.offense,
        defence: t.defence,
        support: t.support,
    }
}

fn persona_to_js(p: BotPersonaRecord) -> JsBotPersona {
    JsBotPersona {
        character_id: p.character_id,
        version: p.version,
        seed: p.seed,
        primary_drive: p.primary_drive,
        archetype: p.archetype,
        traits: traits_to_js(&p.traits),
        inclinations: inclinations_to_js(&p.inclinations),
        text_card: p.text_card,
        talents: talents_to_js(&p.talents),
        understanding: p.understanding,
        dialogue_voice: p.dialogue_voice,
    }
}

fn anchor_to_js(a: PkAnchor) -> JsPkAnchor {
    JsPkAnchor {
        loc_x: a.loc_x,
        loc_y: a.loc_y,
        loc_z: a.loc_z,
    }
}

fn encounter_to_js(e: &PkEncounter) -> JsPkEncounter {
    JsPkEncounter {
        id: e.id.to_owned(),
        name: e.name.to_owned(),
        anchor: e.anchor.map(anchor_to_js),
        activation_radius: e.activation_radius,
        patrol_radius: e.patrol_radius,
        target_min_level: e.target_min_level,
        target_max_level: e.target_max_level,
    }
}

fn profile_to_js(p: PkProfile) -> JsPkProfile {
    JsPkProfile {
        id: p.id.to_owned(),
        name: p.name.to_owned(),
        anchor: p.anchor.map(anchor_to_js),
        activation_radius: p.activation_radius,
        patrol_radius: p.patrol_radius,
        target_min_level: p.target_min_level,
        target_max_level: p.target_max_level,
        level: p.level,
        encounter_id: p.encounter_id.to_owned(),
    }
}

fn patch_to_js(p: PkBotDataPatch) -> JsPkBotDataPatch {
    JsPkBotDataPatch {
        plan: p.plan.to_owned(),
        full_newbie_blessing: p.full_newbie_blessing,
        loc_x: p.loc_x,
        loc_y: p.loc_y,
        loc_z: p.loc_z,
        home_region: p.home_region.to_owned(),
        visitor: p.visitor,
        pk_profile: profile_to_js(p.pk_profile),
    }
}

#[napi]
pub fn bot_persona_types_catalog() -> JsPersonaTypesCatalog {
    JsPersonaTypesCatalog {
        traits: persona_pk::TRAIT_NAMES
            .iter()
            .map(|&s| s.to_owned())
            .collect(),
        inclinations: persona_pk::INCLINATION_NAMES
            .iter()
            .map(|&s| s.to_owned())
            .collect(),
        type_ids: persona_pk::TYPES
            .iter()
            .map(|t| t.id.to_owned())
            .collect(),
        types: persona_pk::TYPES
            .iter()
            .map(|t| JsPersonaTypeEntry {
                id: t.id.to_owned(),
                drive: t.drive.to_owned(),
                share: t.share,
                circle: t.circle.iter().map(|&s| s.to_owned()).collect(),
                traits: traits_to_js(&t.traits),
                inclinations: inclinations_to_js(&t.inclinations),
            })
            .collect(),
        class_families: persona_pk::CLASS_FAMILIES
            .iter()
            .map(|&(class_id, families)| JsClassFamilyEntry {
                class_id,
                families: families.iter().map(|&s| s.to_owned()).collect(),
            })
            .collect(),
    }
}

#[napi]
pub fn bot_persona_primary_drives() -> Vec<String> {
    PRIMARY_DRIVES.iter().map(|&s| s.to_owned()).collect()
}

#[napi]
pub fn bot_persona_hash(seed: String, salt: String) -> u32 {
    persona_pk::hash(&seed, &salt)
}

#[napi]
pub fn bot_persona_random(seed: String, salt: String) -> f64 {
    persona_pk::random(&seed, &salt)
}

#[napi]
pub fn bot_persona_families_of(class_id: f64) -> Vec<String> {
    persona_pk::families_of(class_id)
        .iter()
        .map(|&s| s.to_owned())
        .collect()
}

#[napi]
pub fn bot_persona_is_dwarf(class_id: f64) -> bool {
    persona_pk::is_dwarf(class_id)
}

#[napi]
pub fn bot_persona_in_circle(type_id: String, class_id: f64) -> Result<bool> {
    persona_pk::in_circle(&type_id, class_id)
        .ok_or_else(|| Error::new(Status::InvalidArg, format!("unknown persona type: {type_id}")))
}

#[napi]
pub fn bot_persona_candidates(class_id: f64, drive: Option<String>) -> Vec<String> {
    persona_pk::candidates(class_id, drive.as_deref())
        .into_iter()
        .map(str::to_owned)
        .collect()
}

#[napi]
pub fn bot_persona_choose_type(
    class_id: f64,
    seed: String,
    counts: Float64Array,
    total: f64,
    drive: Option<String>,
    salt: String,
) -> Option<String> {
    let n = counts.len().min(TYPE_COUNT);
    let mut buf = [0.0f64; TYPE_COUNT];
    buf[..n].copy_from_slice(&counts[..n]);
    persona_pk::choose_type(class_id, &seed, &buf, total, drive.as_deref(), &salt)
        .map(str::to_owned)
}

#[napi]
pub fn bot_persona_roll_traits(type_id: String, seed: String, salt: String) -> Result<JsTraits> {
    persona_pk::roll_traits(&type_id, &seed, &salt)
        .map(|t| traits_to_js(&t))
        .map_err(|msg| Error::new(Status::InvalidArg, msg))
}

#[napi]
pub fn bot_persona_roll_inclinations(
    type_id: String,
    seed: String,
    salt: String,
) -> Result<JsInclinations> {
    persona_pk::roll_inclinations(&type_id, &seed, &salt)
        .map(|i| inclinations_to_js(&i))
        .map_err(|msg| Error::new(Status::InvalidArg, msg))
}

#[napi]
pub fn bot_persona_talents(
    assertiveness: f64,
    ambition: f64,
    caution: f64,
    resilience: f64,
    empathy: f64,
    sociability: f64,
) -> JsTalents {
    let t = Traits {
        sociability,
        commitment: 0.0,
        caution,
        ambition,
        assertiveness,
        empathy,
        resilience,
    };
    talents_to_js(&persona_pk::talents(&t))
}

#[napi]
pub fn bot_persona_understanding(
    drive: String,
    caution: f64,
    speculation: f64,
    character_id: f64,
) -> f64 {
    persona_pk::understanding(&drive, caution, speculation, character_id)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_persona_text_card(
    archetype: String,
    primary_drive: String,
    sociability: f64,
    commitment: f64,
    caution: f64,
    assertiveness: f64,
    empathy: f64,
    resilience: f64,
) -> String {
    let t = Traits {
        sociability,
        commitment,
        caution,
        ambition: 0.0,
        assertiveness,
        empathy,
        resilience,
    };
    persona_pk::build_text_card(&archetype, &primary_drive, &t)
}

#[napi]
pub fn bot_persona_generate(
    character_id: f64,
    class_id: f64,
    seed: String,
    counts: Float64Array,
    total: f64,
    selected_type: Option<String>,
) -> Option<JsBotPersona> {
    let n = counts.len().min(TYPE_COUNT);
    let mut buf = [0.0f64; TYPE_COUNT];
    buf[..n].copy_from_slice(&counts[..n]);
    persona_pk::generate(
        character_id,
        class_id,
        &seed,
        &buf,
        total,
        selected_type.as_deref(),
    )
    .map(persona_to_js)
}

#[napi]
pub fn bot_persona_from_table_row(
    character_id: f64,
    seed: String,
    primary_drive: String,
    archetype: String,
    values: Float64Array,
) -> Result<JsBotPersona> {
    if values.len() < 10 {
        return Err(Error::from_reason(
            "bot_persona_from_table_row requires 10 numeric values",
        ));
    }
    let traits = Traits::from_array([
        values[0], values[1], values[2], values[3], values[4], values[5], values[6],
    ]);
    let inclinations = Inclinations::from_array([values[7], values[8], values[9]]);
    Ok(persona_to_js(persona_pk::with_derived(
        character_id,
        persona_pk::VERSION,
        seed,
        primary_drive,
        archetype,
        traits,
        inclinations,
        "",
    )))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_persona_normalize(
    character_id: f64,
    version: f64,
    seed: String,
    primary_drive: String,
    archetype: String,
    values: Float64Array,
    text_card: String,
    created_at: f64,
    updated_at: f64,
) -> Result<Option<JsNormalizedBotPersona>> {
    if values.len() < 10 {
        return Err(Error::from_reason(
            "bot_persona_normalize requires 10 numeric values",
        ));
    }
    let raw_traits = [
        values[0], values[1], values[2], values[3], values[4], values[5], values[6],
    ];
    let raw_inclinations = [values[7], values[8], values[9]];
    Ok(persona_pk::normalize(
        character_id,
        version,
        &seed,
        &primary_drive,
        &archetype,
        raw_traits,
        raw_inclinations,
        &text_card,
        created_at,
        updated_at,
    )
    .map(|norm| {
        let p = norm.persona;
        JsNormalizedBotPersona {
            character_id: p.character_id,
            version: p.version,
            seed: p.seed,
            primary_drive: p.primary_drive,
            archetype: p.archetype,
            traits: traits_to_js(&p.traits),
            inclinations: inclinations_to_js(&p.inclinations),
            text_card: p.text_card,
            talents: talents_to_js(&p.talents),
            understanding: p.understanding,
            dialogue_voice: p.dialogue_voice,
            created_at: norm.created_at,
            updated_at: norm.updated_at,
        }
    }))
}

#[napi]
pub fn bot_pk_profile_catalog() -> JsPkCatalog {
    JsPkCatalog {
        encounters: persona_pk::ENCOUNTERS.iter().map(encounter_to_js).collect(),
        pk_bots: persona_pk::PK_BOTS
            .iter()
            .map(|b| JsPkBotSpec {
                name: b.name.to_owned(),
                username: b.username.to_owned(),
                race: b.race,
                class_id: b.class_id,
                sex: b.sex,
                level: b.level,
                karma: b.karma,
                pk: b.pk,
                encounter_id: b.encounter_id.to_owned(),
                dynamic_starter: if b.dynamic_starter { Some(true) } else { None },
            })
            .collect(),
    }
}

#[napi]
pub fn bot_pk_profile_fallback_anchors() -> Vec<JsPkAnchor> {
    persona_pk::FALLBACK_ANCHORS
        .iter()
        .copied()
        .map(anchor_to_js)
        .collect()
}

#[napi]
pub fn bot_pk_profile_encounter_for(id: String) -> Option<JsPkEncounter> {
    persona_pk::encounter_for(&id).map(encounter_to_js)
}

#[napi]
pub fn bot_pk_profile_for(
    encounter_id: String,
    level: f64,
    has_anchor: bool,
    anchor_x: f64,
    anchor_y: f64,
    anchor_z: f64,
) -> Option<JsPkProfile> {
    let anchor = if has_anchor {
        Some(PkAnchor {
            loc_x: anchor_x,
            loc_y: anchor_y,
            loc_z: anchor_z,
        })
    } else {
        None
    };
    persona_pk::profile_for(&encounter_id, level, anchor).map(profile_to_js)
}

#[napi]
pub fn bot_pk_profile_as_bot_data(
    encounter_id: String,
    level: f64,
    anchor_x: f64,
    anchor_y: f64,
    anchor_z: f64,
) -> Option<JsPkBotDataPatch> {
    let anchor = PkAnchor {
        loc_x: anchor_x,
        loc_y: anchor_y,
        loc_z: anchor_z,
    };
    persona_pk::as_bot_data_patch(&encounter_id, level, Some(anchor), None).map(patch_to_js)
}

#[napi]
pub fn bot_pk_profile_materialize_bots(
    anchors_flat: Float64Array,
    random_draws: Float64Array,
) -> Result<Vec<JsPkMaterializedBot>> {
    if anchors_flat.len() % 3 != 0 {
        return Err(Error::from_reason(
            "anchors_flat length must be a multiple of 3",
        ));
    }
    let anchors: Vec<PkAnchor> = anchors_flat
        .chunks_exact(3)
        .map(|c| PkAnchor {
            loc_x: c[0],
            loc_y: c[1],
            loc_z: c[2],
        })
        .collect();
    Ok(persona_pk::materialize_bots(&anchors, &random_draws)
        .into_iter()
        .map(|m| {
            let b = m.spec;
            let p = m.patch;
            JsPkMaterializedBot {
                name: b.name.to_owned(),
                username: b.username.to_owned(),
                race: b.race,
                class_id: b.class_id,
                sex: b.sex,
                level: b.level,
                karma: b.karma,
                pk: b.pk,
                encounter_id: b.encounter_id.to_owned(),
                dynamic_starter: if b.dynamic_starter { Some(true) } else { None },
                plan: p.plan.to_owned(),
                full_newbie_blessing: p.full_newbie_blessing,
                loc_x: p.loc_x,
                loc_y: p.loc_y,
                loc_z: p.loc_z,
                home_region: p.home_region.to_owned(),
                visitor: p.visitor,
                pk_profile: profile_to_js(p.pk_profile),
            }
        })
        .collect())
}
