//! Request quotas: at most N new units per member and category in a rolling
//! window of D days. Over the quota a request waits for an admin instead of
//! being approved by request mode `auto`; nobody is ever blocked.
//!
//! What counts: each unit a member's own request started or restarts
//! (movie, season, album, scene, podcast), from the moment it was
//! requested, while it is pending, approved or later (removed included).
//! Not counted: units attached to an acquisition that was already approved
//! or running, units already available (no item is created), and items that
//! were rejected, withdrawn (cancelled) or revoked.
//!
//! Whether a unit attaches is decided once, when it is requested: an item
//! that waits for an admin counts even if someone else's request started
//! the unit before the admin approves it (its approval then attaches).

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::requests::{Admission, Decision};

/// At most `limit` new units per rolling `days` days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    limit: u16,
    days: u16,
}

impl Quota {
    pub const MAX_LIMIT: u16 = 999;
    pub const MAX_DAYS: u16 = 365;

    /// A quota of `limit` (1–999) units per `days` (1–365) days; `None`
    /// outside those bounds.
    #[must_use]
    pub fn new(limit: i64, days: i64) -> Option<Self> {
        let limit = u16::try_from(limit).ok()?;
        let days = u16::try_from(days).ok()?;
        ((1..=Self::MAX_LIMIT).contains(&limit) && (1..=Self::MAX_DAYS).contains(&days))
            .then_some(Self { limit, days })
    }

    #[must_use]
    pub const fn limit(self) -> u16 {
        self.limit
    }

    #[must_use]
    pub const fn days(self) -> u16 {
        self.days
    }

    /// The window's length.
    #[must_use]
    pub fn window(self) -> TimeDelta {
        TimeDelta::days(i64::from(self.days))
    }

    /// Units requested after this moment are in the window ending at `now`;
    /// a unit requested exactly then has just left it.
    #[must_use]
    pub fn window_start(self, now: DateTime<Utc>) -> DateTime<Utc> {
        now - self.window()
    }
}

/// Why an item waits for an admin when the member's quota was the reason
/// ([`crate::requests::held_by_quota`]): `used` units were counted in the
/// window of `limit` per `days` days when it was requested ("over quota:
/// 5 of 5 in 7 days"). Kept as it was then; later quota changes do not
/// rewrite it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverQuota {
    pub used: u32,
    pub limit: u16,
    pub days: u16,
}

impl OverQuota {
    /// The marker for an item requested with `used` units already counted
    /// against `quota`.
    #[must_use]
    pub fn new(used: usize, quota: Quota) -> Self {
        Self {
            used: u32::try_from(used).unwrap_or(u32::MAX),
            limit: quota.limit,
            days: quota.days,
        }
    }
}

/// A member's own quota setting in one category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuotaOverride {
    /// The category default applies.
    #[default]
    Inherit,
    /// No quota, whatever the category default.
    Unlimited,
    /// This quota instead of the category default.
    Limited(Quota),
}

/// The quota that applies to a member: their override, else the category
/// default, else none (unlimited).
#[must_use]
pub const fn effective_quota(member: QuotaOverride, default: Option<Quota>) -> Option<Quota> {
    match member {
        QuotaOverride::Inherit => default,
        QuotaOverride::Unlimited => None,
        QuotaOverride::Limited(quota) => Some(quota),
    }
}

/// Whether one more counted unit goes over the quota, with `used` units
/// already counted in the window. Never without a quota.
#[must_use]
pub fn over_quota(used: usize, quota: Option<Quota>) -> bool {
    quota.is_some_and(|q| used >= usize::from(q.limit))
}

/// Whether a stored item counts against its member's quota: pending,
/// approved or removed, and not admitted by attaching to an acquisition
/// that was already approved or running.
#[must_use]
pub const fn counts(decision: Decision, attached: bool) -> bool {
    !attached
        && matches!(
            decision,
            Decision::PendingApproval | Decision::Approved | Decision::Removed
        )
}

impl Admission {
    /// Whether the new item counts against the member's quota: it waits
    /// for an admin or starts (or restarts) an acquisition. Attaching costs
    /// nothing extra; an available unit creates no item.
    #[must_use]
    pub const fn counts(self) -> bool {
        matches!(self, Self::Pending | Self::Approved)
    }
}

/// When the member is within the quota again: the moment enough counted
/// units left the window that one more fits. `requested` holds when each
/// counted unit in the window was requested, oldest first. `None` while
/// one more fits now.
#[must_use]
pub fn next_free_at(requested: &[DateTime<Utc>], quota: Quota) -> Option<DateTime<Utc>> {
    let excess = requested.len().checked_sub(usize::from(quota.limit))?;
    requested.get(excess).map(|at| *at + quota.window())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn q(limit: i64, days: i64) -> Quota {
        Quota::new(limit, days).unwrap_or_else(|| panic!("{limit}/{days}"))
    }

    fn at(day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap()
    }

    #[test]
    fn quota_bounds() {
        for (limit, days, ok) in [
            (1, 1, true),
            (999, 365, true),
            (5, 7, true),
            (0, 7, false),
            (1000, 7, false),
            (-1, 7, false),
            (5, 0, false),
            (5, 366, false),
            (5, i64::MAX, false),
        ] {
            assert_eq!(Quota::new(limit, days).is_some(), ok, "{limit}/{days}");
        }
        let quota = q(5, 7);
        assert_eq!((quota.limit(), quota.days()), (5, 7));
        assert_eq!(quota.window_start(at(8)), at(1));
    }

    #[test]
    fn override_then_default_then_unlimited() {
        let default = Some(q(5, 7));
        let own = q(10, 30);
        for (member, default, expected) in [
            (QuotaOverride::Inherit, default, default),
            (QuotaOverride::Inherit, None, None),
            (QuotaOverride::Unlimited, default, None),
            (QuotaOverride::Unlimited, None, None),
            (QuotaOverride::Limited(own), default, Some(own)),
            (QuotaOverride::Limited(own), None, Some(own)),
        ] {
            assert_eq!(effective_quota(member, default), expected, "{member:?}");
        }
        assert_eq!(QuotaOverride::default(), QuotaOverride::Inherit);
    }

    #[test]
    fn over_quota_from_the_limit_on() {
        let quota = Some(q(5, 7));
        for (used, over) in [(0, false), (4, false), (5, true), (6, true)] {
            assert_eq!(over_quota(used, quota), over, "{used}");
        }
        assert!(!over_quota(usize::MAX, None));
    }

    #[test]
    fn counted_items() {
        use Decision as D;
        for (decision, counted) in [
            (D::PendingApproval, true),
            (D::Approved, true),
            (D::Removed, true),
            (D::Rejected, false),
            (D::Cancelled, false),
            (D::Revoked, false),
        ] {
            assert_eq!(counts(decision, false), counted, "{decision:?}");
            assert!(!counts(decision, true), "attached {decision:?}");
        }
        for (admission, counted) in [
            (Admission::Pending, true),
            (Admission::Approved, true),
            (Admission::Attached, false),
            (Admission::AlreadyAvailable, false),
        ] {
            assert_eq!(admission.counts(), counted, "{admission:?}");
        }
    }

    #[test]
    fn next_free_slot() {
        let quota = q(2, 7);
        let week = TimeDelta::days(7);
        assert_eq!(next_free_at(&[], quota), None);
        assert_eq!(next_free_at(&[at(1)], quota), None);
        // Full: the oldest leaving frees a slot.
        assert_eq!(next_free_at(&[at(1), at(3)], quota), Some(at(1) + week));
        // Over (approved over quota): the second oldest must leave too.
        assert_eq!(
            next_free_at(&[at(1), at(3), at(4)], quota),
            Some(at(3) + week)
        );
    }
}
