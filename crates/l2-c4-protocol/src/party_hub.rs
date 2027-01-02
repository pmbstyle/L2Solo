//! Versioned companion window carried in an ordinary C4 NpcHtml message.
//! Integers here are decimal text, not binary packet fields. A row's action
//! mask describes that exact revision. It never grants server-side privileges.
use std::fmt::Write;
pub const HOLD: u16 = 1;
pub const PULL: u16 = 2;
pub const CALL: u16 = 4;
pub const LEADER: u16 = 8;
pub const KICK: u16 = 16;
pub const INVITE: u16 = 32;
pub const CONST: u16 = 64;
pub const REMOVE: u16 = 128;
pub const ADD: u16 = 256;
pub const SORTS: [&str; 4] = ["level_asc", "level_desc", "name_asc", "name_desc"];

#[derive(Debug, Default, Clone)]
pub struct Row {
    pub id: i64,
    pub name: String,
    pub level: i32,
    pub class_id: Option<i32>,
    pub detail: String,
    pub note: String,
    pub actions: u16,
    pub selected: bool,
    pub leader: bool,
    pub count: usize,
    pub expected: usize,
    pub crest_id: i64,
}
#[derive(Debug, Default, Clone)]
pub struct Group {
    pub number: u32,
    pub leader: i64,
    pub name: String,
    pub count: usize,
    pub movement: &'static str,
}
impl Group {
    pub fn key(&self) -> String {
        if self.number == 0 {
            "main".into()
        } else {
            format!("p{}", self.number)
        }
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub provider: usize,
    pub id: u32,
    pub level: i32,
    pub kind: char,
    pub assigned: u16,
    pub allowed: u16,
    pub manual: u16,
}
#[derive(Debug, Default, Clone)]
pub struct Snapshot {
    pub version: u8,
    pub epoch: u64,
    pub revision: u64,
    pub leader: bool,
    pub tab: String,
    pub scope: String,
    pub source: String,
    pub page: usize,
    pub pages: usize,
    pub total: usize,
    pub group_page: usize,
    pub group_pages: usize,
    pub group_total: usize,
    pub selected: usize,
    pub combat: &'static str,
    pub movement: &'static str,
    pub pull: &'static str,
    pub loot: bool,
    pub query: String,
    pub level: String,
    pub role: String,
    pub sort: String,
    pub message: String,
    pub can_create: bool,
    pub saved: bool,
    pub groups: Vec<Group>,
    pub rows: Vec<Row>,
    pub plan: Vec<Entry>,
}

pub fn field(value: &str, limit: usize) -> String {
    let mut size = 0;
    value
        .chars()
        .take_while(|c| {
            size += c.len_utf16();
            size <= limit
        })
        .map(|c| if c < ' ' || c == '\u{7f}' { ' ' } else { c })
        .collect()
}

impl Snapshot {
    pub fn encode(&self) -> Option<String> {
        if !matches!(self.version, 1 | 2)
            || self.groups.len() > 8
            || self.rows.len() > 9
            || self.plan.len() > 256
        {
            return None;
        }
        let mut s = format!("L2SOLO_PARTY_HUB_V{}\nstate", self.version);
        macro_rules! fields {
            ($($v:expr),+ $(,)?)=>{$(write!(&mut s,"\t{}",$v).ok()?;)+};
        }
        fields!(
            self.epoch,
            self.revision,
            1,
            self.leader as u8,
            field(&self.tab, 16),
            field(&self.scope, 16),
            field(&self.source, 16),
            self.page,
            self.pages.max(1),
            self.total,
            self.group_page,
            self.group_pages.max(1),
            self.group_total,
            self.selected,
            self.combat,
            self.movement,
            self.pull,
            self.loot as u8,
            field(&self.query, 16),
            field(&self.level, 12),
            field(&self.role, 16),
            field(&self.message, 96),
            0,
            self.can_create as u8,
            self.saved as u8,
            self.groups.len(),
            self.rows.len()
        );
        if self.version == 2 {
            fields!(if SORTS.contains(&self.sort.as_str()) {
                self.sort.as_str()
            } else {
                SORTS[0]
            });
        }
        for g in &self.groups {
            s.push_str("\ngroup");
            fields!(g.key(), g.leader, field(&g.name, 32), g.count, g.movement);
        }
        let crest = self.version == 2 && self.tab == "recruit" && self.source != "clan";
        for row in &self.rows {
            s.push_str("\nrow");
            fields!(
                row.id,
                field(&row.name, 32),
                row.level,
                row.class_id.unwrap_or(-1),
                field(&row.detail, 40),
                field(&row.note, 64),
                row.actions,
                row.selected as u8,
                row.leader as u8,
                if crest {
                    row.crest_id
                } else {
                    row.count as i64
                },
                row.expected
            );
        }
        for e in &self.plan {
            if self.version != 2
                || e.provider >= self.rows.len()
                || !matches!(e.kind, 'a' | 'b' | 'h' | 'm')
                || e.assigned & !e.allowed != 0
                || e.manual & !e.assigned != 0
                || e.allowed >> self.rows.len() != 0
            {
                return None;
            }
            write!(
                s,
                "\nplan\t{},{},{},{},{},{},{}",
                e.provider, e.id, e.level, e.kind, e.assigned, e.allowed, e.manual
            )
            .ok()?;
        }
        (s.encode_utf16().count() <= 8192).then_some(s)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn v1_v2_exact_columns_and_unicode_limits() {
        let mut v = Snapshot {
            version: 1,
            epoch: 1,
            revision: 2,
            tab: "recruit".into(),
            scope: "main".into(),
            source: "finder".into(),
            query: "A\tB".into(),
            level: "all".into(),
            role: "all".into(),
            combat: "assist",
            movement: "follow",
            pull: "auto",
            loot: true,
            group_total: 1,
            total: 1,
            rows: vec![Row {
                id: 7,
                name: "N\nT".into(),
                class_id: Some(9),
                level: 32,
                actions: INVITE,
                crest_id: 42,
                ..Default::default()
            }],
            ..Default::default()
        };
        let v1 = v.encode().unwrap();
        assert_eq!(
            v1,
            "L2SOLO_PARTY_HUB_V1\nstate\t1\t2\t1\t0\trecruit\tmain\tfinder\t0\t1\t1\t0\t1\t1\t0\tassist\tfollow\tauto\t1\tA B\tall\tall\t\t0\t0\t0\t0\t1\nrow\t7\tN T\t32\t9\t\t\t32\t0\t0\t0\t0"
        );
        v.version = 2;
        let v2 = v.encode().unwrap();
        assert!(v2.contains("\tlevel_asc\nrow\t"));
        assert!(v2.ends_with("\t42\t0"));
        assert_eq!(field("🦊\0abc", 4), "🦊 a");
        v.rows.resize(10, Row::default());
        assert!(v.encode().is_none())
    }
}
