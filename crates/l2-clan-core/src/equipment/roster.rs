//! ClanEquipmentService.equipmentRoster for non-raid sources. The caller
//! supplies only members who can actually leave for the selected floor.
use crate::goal::{OperationMemberInput, operation_members};

/// The existing party stays together while the same beneficiary is hunting.
/// On a fresh call preserve the role ordering and the two indispensable
/// seats even if an operation is smaller than a normal hunting party.
pub fn equipment_roster(
    candidates: &[OperationMemberInput],
    beneficiary: f64,
    maximum: usize,
    spoil: bool,
    can_spoil: impl Fn(f64) -> bool,
) -> Vec<f64> {
    if maximum < 2
        || !candidates
            .iter()
            .any(|m| m.available && m.id == beneficiary)
    {
        return vec![];
    }
    let cap = maximum.min(9);
    let mut selected = operation_members(candidates, cap as f64, 9.);
    if !selected.contains(&beneficiary) {
        if selected.len() >= cap {
            selected.pop();
        }
        selected.insert(0, beneficiary);
    }
    if spoil && !selected.iter().copied().any(&can_spoil) {
        let Some(provider) = candidates.iter().find(|m| m.available && can_spoil(m.id)) else {
            return vec![];
        };
        // JS pops the last slot, which can be the intended recipient.
        if selected.len() >= cap {
            let Some(i) = selected.iter().rposition(|&id| id != beneficiary) else {
                return vec![];
            };
            selected.remove(i);
        }
        selected.push(provider.id);
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_only_spoiler_cannot_displace_the_beneficiary_in_the_last_seat() {
        let candidates = ["tank", "healer", "buffer", "spoiler"].map(|role| OperationMemberInput {
            id: match role {
                "tank" => 1.,
                "healer" => 2.,
                "buffer" => 3.,
                _ => 4.,
            },
            role: role.into(),
            level: 45.,
            available: true,
        });
        assert_eq!(
            equipment_roster(&candidates, 2., 2, true, |id| id == 4.),
            [2., 4.]
        );
        assert_eq!(
            equipment_roster(&candidates, 4., 3, false, |_| false),
            [4., 1., 2.]
        );
        assert!(equipment_roster(&candidates, 2., 3, true, |_| false).is_empty());
        assert!(equipment_roster(&candidates, 5., 3, false, |_| false).is_empty());
        assert!(equipment_roster(&candidates, 1., 1, false, |_| false).is_empty());
    }
}
