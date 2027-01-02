//! Older clients negotiate each window separately. These payloads travel in
//! NpcHtml packets. Limits count UTF-16 code units, including separators.
use crate::party_hub::{INVITE, Snapshot, field};
use std::fmt::Write;

const ROWS: usize = 8;
fn finish(text: String) -> Option<String> {
    (text.encode_utf16().count() <= 8192).then_some(text)
}

#[derive(Debug, Default)]
pub struct Identity {
    pub name: String,
    pub level: i32,
    pub class_id: u32,
    pub class_name: String,
}
impl Identity {
    fn append(&self, s: &mut String) {
        let _ = write!(
            s,
            "\t{}\t{}\t{}\t{}",
            field(&self.name, 32),
            self.level,
            self.class_id,
            field(&self.class_name, 40)
        );
    }
}
#[derive(Debug)]
pub enum StatusRow {
    Bot(Identity, String),
    Field(String, String),
}
#[derive(Debug, Default)]
pub struct StatusPage {
    pub tab: &'static str,
    pub page: usize,
    pub pages: usize,
    pub total: usize,
    pub open: bool,
    pub bot: Identity,
    pub phase: &'static str,
    pub hp: u8,
    pub mp: u8,
    pub message: String,
    pub rows: Vec<StatusRow>,
}
impl StatusPage {
    pub fn encode(&self) -> Option<String> {
        if self.rows.len() > ROWS
            || !matches!(self.tab, "list" | "overview" | "details")
            || !matches!(self.phase, "active" | "background" | "list" | "missing")
            || self.page >= self.pages
            || self.hp > 101
            || self.mp > 101
        {
            return None;
        }
        let mut s = format!(
            "L2SOLO_STATUS_V1\nstate\t{}\t{}\t{}\t{}\t{}\t{}",
            self.tab,
            self.page,
            self.pages,
            self.total,
            u8::from(self.open),
            self.rows.len()
        );
        self.bot.append(&mut s);
        let _ = write!(
            s,
            "\t{}\t{}\t{}\t{}",
            self.phase,
            self.hp,
            self.mp,
            field(&self.message, 96)
        );
        for row in &self.rows {
            match row {
                StatusRow::Bot(who, summary) if self.tab == "list" => {
                    s.push_str("\nbot");
                    who.append(&mut s);
                    let _ = write!(s, "\t{}", field(summary, 96));
                }
                StatusRow::Field(label, value) if self.tab != "list" => {
                    let _ = write!(s, "\nfield\t{}\t{}", field(label, 32), field(value, 64));
                }
                _ => return None,
            }
        }
        finish(s)
    }
}

pub struct Candidate<'a> {
    pub role: &'a str,
    pub active: bool,
    pub trust: f64,
    pub familiarity: f64,
    pub activity: &'a str,
    pub region: &'a str,
}

pub fn recruitment(
    v: &Snapshot,
    open: bool,
    threshold: u32,
    data: &[Candidate<'_>],
) -> Option<String> {
    if v.page >= v.pages || v.rows.len() > ROWS || v.rows.len() != data.len() {
        return None;
    }
    let mut s = match v.source.as_str() {
        "finder" => format!(
            "L2SOLO_FINDER_V1\nstate\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            field(&v.query, 16),
            field(&v.level, 16),
            field(&v.role, 16),
            v.page,
            v.pages,
            v.total,
            u8::from(open),
            data.len(),
            field(&v.message, 64)
        ),
        "friends" | "add" => format!(
            "L2SOLO_FRIENDS_V1\nstate\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            v.source,
            v.page,
            u8::from(v.page + 1 < v.pages),
            v.selected,
            threshold,
            u8::from(open),
            data.len(),
            field(&v.message, 96)
        ),
        _ => return None,
    };
    for (r, d) in v.rows.iter().zip(data) {
        let id = r.class_id.unwrap_or_default();
        if v.source == "finder" {
            let ok = r.actions & INVITE != 0;
            let _ = write!(
                s,
                "\ncandidate\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                field(&r.name, 32),
                r.level,
                id,
                field(&r.detail, 40),
                field(d.role, 16),
                u8::from(ok),
                if ok {
                    String::new()
                } else {
                    field(&r.note, 64)
                },
                if d.active { "active" } else { "background" }
            );
        } else {
            if !d.trust.is_finite() || !d.familiarity.is_finite() {
                return None;
            }
            let _ = write!(
                s,
                "\nfriend\t{}\t{}\t{}\t{}\t{}\t{}\t{:.1}\t{:.1}\t{}\t{}\t{}\t{}",
                r.id,
                field(&r.name, 32),
                r.level,
                id,
                field(&r.detail, 40),
                field(d.role, 16),
                d.trust,
                d.familiarity,
                u8::from(r.selected),
                field(d.activity, 32),
                field(d.region, 48),
                u8::from(d.trust >= f64::from(threshold))
            );
        }
    }
    finish(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::party_hub::Row;
    #[test]
    fn js_v1_status_and_directory_records_are_tab_safe_and_bounded() {
        let mut p = StatusPage {
            tab: "overview",
            pages: 1,
            phase: "background",
            total: 1,
            hp: 101,
            mp: 0,
            open: true,
            bot: Identity {
                name: "Nika".into(),
                level: 40,
                class_id: 30,
                class_name: "Oracle".into(),
            },
            ..Default::default()
        };
        p.rows
            .push(StatusRow::Field("Region".into(), "Gludio\tGate\n".into()));
        assert_eq!(
            p.encode().unwrap(),
            "L2SOLO_STATUS_V1\nstate\toverview\t0\t1\t1\t1\t1\tNika\t40\t30\tOracle\tbackground\t101\t0\t\nfield\tRegion\tGludio Gate "
        );
        p.tab = "list";
        assert!(p.encode().is_none());
        p.tab = "details";
        for _ in 0..8 {
            p.rows.push(StatusRow::Field("Name".into(), "Nika".into()))
        }
        assert!(p.encode().is_none());

        let mut v = Snapshot {
            pages: 1,
            total: 1,
            level: "all".into(),
            role: "all".into(),
            source: "finder".into(),
            rows: vec![Row {
                id: 50,
                name: "Nika".into(),
                level: 40,
                class_id: Some(30),
                detail: "Oracle".into(),
                actions: INVITE,
                ..Default::default()
            }],
            ..Default::default()
        };
        let data = [Candidate {
            role: "healer",
            active: true,
            trust: 6.0,
            familiarity: 7.5,
            activity: "town",
            region: "Giran",
        }];
        assert_eq!(
            recruitment(&v, true, 6, &data).unwrap(),
            "L2SOLO_FINDER_V1\nstate\t\tall\tall\t0\t1\t1\t1\t1\t\ncandidate\tNika\t40\t30\tOracle\thealer\t1\t\tactive"
        );
        v.source = "friends".into();
        assert_eq!(
            recruitment(&v, false, 6, &data).unwrap(),
            "L2SOLO_FRIENDS_V1\nstate\tfriends\t0\t0\t0\t6\t0\t1\t\nfriend\t50\tNika\t40\t30\tOracle\thealer\t6.0\t7.5\t0\ttown\tGiran\t1"
        );
        assert!(recruitment(&v, true, 6, &[]).is_none());
    }
}
