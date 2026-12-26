//! Extend's Ting notification types (1.1.0).
//!
//! Ting knows each app's notification types by their full name (`extend.deviceWoken`): the app id, a
//! dot, and a name of ASCII letters and digits only. Extend's server registers them in Ting. The
//! API's `missing_types` lists the ones Ting reported unknown when Extend sent a Ting; the CLI lists
//! them with [`TingType::description`]. (2.0: the 1.x `register_command`, which built Extend 3's Ting
//! registration command, is gone. 2.2: the names were `device.woken` and the like, which Ting
//! refuses.)

use uuid::Uuid;

/// One of Extend's Ting types. Its full name is `{app_id}.{event}` (`extend.deviceWoken`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TingType {
    /// The name after the app id: ASCII letters and digits only, or Ting refuses it.
    pub event: &'static str,
    /// What it tells the recipient, as registered.
    pub description: &'static str,
}

impl TingType {
    pub fn full_name(&self, app_id: &str) -> String {
        format!("{app_id}.{}", self.event)
    }
}

/// A Silicon asks to use a device another Silicon is using. It goes to the Silicon using it (given
/// access through the same pair, and in the asker's circle: the same custodian) or to the Carbon
/// who gave that Silicon access.
pub const DEVICE_REQUESTED: TingType = TingType {
    event: "deviceRequested",
    description: "A Silicon asks to use a device another Silicon is using",
};
/// A Silicon asks its Carbon to wake a device.
pub const WAKE_REQUESTED: TingType = TingType {
    event: "deviceWakeRequested",
    description: "A Silicon asks its Carbon to wake a device",
};
/// A device a Silicon asked to wake is awake.
pub const WOKEN: TingType = TingType {
    event: "deviceWoken",
    description: "A device a Silicon asked to wake is awake",
};
/// A Carbon turned down a request to wake a device.
pub const WAKE_DECLINED: TingType = TingType {
    event: "deviceWakeDeclined",
    description: "A Carbon turned down a request to wake a device",
};

/// Every type Extend sends.
pub const ALL_TYPES: [TingType; 4] = [DEVICE_REQUESTED, WAKE_REQUESTED, WOKEN, WAKE_DECLINED];

/// Finds a type by its full name (`extend.deviceWoken`) or its event (`deviceWoken`).
pub fn find(name: &str) -> Option<TingType> {
    let event = name.split_once('.').map_or(name, |(_, e)| e);
    ALL_TYPES.into_iter().find(|t| t.event == event)
}

/// Ting idempotency key of the Carbon's Ting for one ask of a wake request.
pub fn wake_requested_key(wake_id: Uuid, ask: i64) -> String {
    format!("wake:{wake_id}:{ask}")
}

/// Ting idempotency key of the Silicon's "it's awake" Ting.
pub fn woken_key(wake_id: Uuid) -> String {
    format!("woken:{wake_id}")
}

/// Ting idempotency key of the Silicon's "declined" Ting.
pub fn declined_key(wake_id: Uuid) -> String {
    format!("declined:{wake_id}")
}

open_enum! {
    /// Who ended a wake request as woken, in `extend.deviceWoken` (never which Carbon).
    pub enum WokenBy {
        /// The device reported itself awake.
        Device => "device",
        /// A Carbon answered "It's awake".
        Carbon => "carbon",
    }
}

open_enum! {
    /// In `extend.deviceWoken`: what the asking Silicon can do now.
    pub enum WakeNow {
        /// Nobody is using the device: start a session.
        Free => "free",
        /// The Silicon already has a session on it.
        Yours => "yours",
        /// Another Silicon is using it: ask for it with `request send`.
        InUse => "in_use",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_commands() {
        assert_eq!(WAKE_REQUESTED.full_name("extend"), "extend.deviceWakeRequested");
        assert_eq!(find("extend.deviceWoken"), Some(WOKEN));
        assert_eq!(find("deviceWoken"), Some(WOKEN));
        assert_eq!(find("extend.deviceRequested"), Some(DEVICE_REQUESTED));
        assert_eq!(find("extend.deviceUnknown"), None);
        // The names before 2.2, which Ting never took.
        assert_eq!(find("extend.device.woken"), None);
        let id = Uuid::nil();
        assert_eq!(wake_requested_key(id, 2), "wake:00000000-0000-0000-0000-000000000000:2");
        assert_eq!(woken_key(id), "woken:00000000-0000-0000-0000-000000000000");
        assert_eq!(declined_key(id), "declined:00000000-0000-0000-0000-000000000000");
    }

    /// Ting's own rule for a type: `<app-id>.<tingid>`, at most 255 bytes, and the tingid is ASCII
    /// letters and digits, without another dot.
    #[test]
    fn ting_takes_every_name() {
        let mut seen = std::collections::HashSet::new();
        for t in ALL_TYPES {
            assert!(
                !t.event.is_empty() && t.event.bytes().all(|b| b.is_ascii_alphanumeric()),
                "Ting refuses {}",
                t.event
            );
            assert!(t.full_name("extend").len() <= 255);
            assert!(seen.insert(t.event), "{} twice", t.event);
            assert_eq!(find(&t.full_name("extend")), Some(t));
        }
    }

    #[test]
    fn open_enums() {
        assert_eq!(serde_json::to_string(&WakeNow::InUse).unwrap(), "\"in_use\"");
        assert_eq!(serde_json::from_str::<WakeNow>("\"later\"").unwrap(), WakeNow::Other);
        assert_eq!(serde_json::from_str::<WokenBy>("\"carbon\"").unwrap(), WokenBy::Carbon);
        assert_eq!(WokenBy::parse("robot"), WokenBy::Other);
    }
}
