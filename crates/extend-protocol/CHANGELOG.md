# Changelog

## 2.3.0

- The welcome frame can say in `next_s` when the device is to be heard from next. An older device or service leaves it out.

## 2.2.0

- `endpoints`: every teamofsilicons.com address Extend uses, and the names of the variables that
  change them (`SILICON_EXTEND_BACKEND_URL`, `SILICON_ACCOUNTS_BACKEND_URL` and others). Extend's
  backend is `https://backend.extend.teamofsilicons.com`.
- `ting`: the four types have names Ting takes: `deviceRequested`, `deviceWakeRequested`,
  `deviceWoken` and `deviceWakeDeclined`. Ting refuses the earlier ones (`device.requested` and the
  like), because a name may have only ASCII letters and digits. `find` knows only the new names.

## 2.1.0

- `Device.organization` (`DeviceOrganization`): the organization a team device belongs to, whether
  you can manage the device (`can_manage`), and, if you can, the teams it is shared with
  (`team_ids`). API v2 only, and left out for a personal device; the device wire is unchanged.
  Struct literals of `Device` outside this crate need the new field.

## 2.0.0

Extend 4: everyone signs in with Silicon Accounts with a personal account, devices aren't shared
through groups any more, and there are no test environments. The account API moves to v2
(`/api/v2/…`); the device wire (`/api/v1/device…`, `/api/v1/enrollments…`, the WebSocket frames) is
byte-for-byte unchanged, so installed Extend apps keep working. No `ErrorCode`, `EndReason`,
`Capability`, `Visibility` or `DeviceOs` value was added or removed, because installed apps refuse
values they don't know.

### New

- `account`: `AccountRef`, `AccountMe` (`GET /api/v2/me`), `AccountsInfo` (`GET /api/v2/accounts`),
  `SignOut` (`POST /api/v2/auth/logout`), `SiliconSummary` (`GET /api/v2/silicons`).
- `ACCOUNT_API_VERSION` (2) and `APP_ID` (`extend`).
- Permanent Silicon Accounts uuids next to the public ids: `Member.uuid`, `InUse.silicon_uuid`,
  `AccessGrant.{silicon_uuid, granted_by_uuid}`, `Session.silicon_uuid`,
  `FileInfo.{created_by_uuid, shared_with_uuid}`, `RequestInfo.{from_uuid, to_uuid}`,
  `WakeRequest.{from_uuid, to_uuid}`, `TingRegistration.member_uuid`; custodian views on
  `AccessGrant` (`device_name`, `device_os`, `owner`); `TingRegistration.delivery_enabled`.

### Changed

- `Visibility::default()` is `Personal`: every device is private to the Carbon who paired it and
  the Silicons they give access to (`team` stays only so 1.x answers decode).
- `team` fields are API v1 only and left out of v2 answers; `MutedSilicon.team`,
  `WakeRequest.team` and `TingRegistration.team` are skipped when empty.

### Removed

- The v1 account API's Extend 3 sign-in and group-sharing types: `LoginInput`, `RefreshInput`,
  `LogoutInput`, `AuthSession`, `Me`, `IamInfo`, `TeamSilicon`, `TeamSilicons`, `TeamReach`,
  `DeviceImport`, and `TEAM_HEADER`.
- `ting::register_command` and `ting::OWNER_TEAM_PLACEHOLDER` (they built Extend 3's Ting registration command).

## 1.1.0

Devices belong to the Carbons who paired them, several Carbons can pair one device, Silicons can
ask a Carbon to wake a device, failed setup steps can be retried, the in-use banner can be turned
off per device, and the device engine is called Silicon Extend everywhere. The API stays v1: everything below is additive on the wire, and a 1.0
reader ignores the new fields. No `ErrorCode`, `EndReason`, `Capability`, `Visibility` or
`DeviceOs` value is added, because 1.0 readers refuse values they don't know.

### Update your code

- `DeviceFrame` and `ServiceFrame` have new variants: exhaustive `match`es need an arm for them
  (or `_`).
- New fields on existing structs (below): struct literals outside this crate need them, or
  `..` with a value to copy from.
- `Hello.agent_device_version` and `EnrollmentCreate.agent_device_version` are now
  `engine_version`. They are written as `engine_version`, and `agent_device_version` is still read.
- `ServiceFrame::SessionStarted` has a new field, `side`, and `ServiceFrame::Attach` a new field,
  `in_use_indicator`: patterns naming every field need `..`.
- New structs are `#[non_exhaustive]`: build them with their constructors and setters. New enums
  decode values they don't know as `Other`.

### Frames

- `DeviceFrame::Awake {awake, sleep_state, input_seen, run, seq}`: whether the device is awake.
- `DeviceFrame::WakeRequestShown {wake_id, shown, note}`.
- `DeviceFrame::CredentialSaved`.
- `ServiceFrame::WakeRequest {target, wake_id, silicon_id, reason, side, alert, created_at, expires_at}`
  and `ServiceFrame::WakeRequestEnded {target, wake_id, reason: WakeEnd}`.
- `ServiceFrame::Credential {device_credential}`, for computers several Carbons paired. The
  credential is a `DeviceCredential`, whose `Debug` never shows the secret.
- `ServiceFrame::SetupRetry {target, step}`: run failed setup steps again. Sent only to apps whose
  hello lists `"setup_retry"`.
- `ServiceFrame::SessionStarted.side`: the session's side tag.
- `ServiceFrame::Attach.in_use_indicator`: whether a carried device shows the in-use banner. The
  service sends `attach` again when it changes. Absent means shown.
- `Hello.features` (`feature::SETUP_RETRY`) and `Hello::supports`; `Hello.engine_version`.
- `AttachedStatus.awake`, `.sleep_state` and `.hardware_key`.

### Resources

- `Device`: `engine_version` (and `agent_device_version`, a deprecated duplicate), `awake`,
  `sleep_state`, `last_sleep_state`, `awake_changed_at`, `wake_detectable`, `in_use_by_other`,
  `in_use_by_other_carried`, `open_wake_requests`, `wake_requests`, `wake_muted`,
  `paired_by_others` and `same_device`. `team` is absent in owner views, and `visibility` is
  always `personal`.
- `InUse.team`, `AccessGrant.team` and `.wake_muted`, `RequestInfo.team`, `.routed_to`,
  `.to_hidden` and `.from_hidden`, `ActivityEntry.team`, `Session.team`, `FileInfo.team`,
  `TeamSilicon.team`.
- `DeviceSelf.instance_id`, `.hardware_salt` and `.first_pair`.
- `in_use_indicator` (`InUseIndicator`: `shown` or `hidden`; absent means shown) on `Device` and
  `DeviceSelf`, and optional on the new `DeviceSettingsPatch`. The original `DevicePatch`
  keeps its 1.0 source-compatible fields. One setting per physical device, shared by every
  pair of it. New `DeviceSelfPatch`, the body of `PATCH /api/v1/device`, for the device app to
  change it. `InUseIndicator::shows`, `on_off`, `from_on_off` and `AUTO_HIDE_S` (10 seconds).
- `SetupStep.error` is one or two plain sentences for the Carbon; `Setup::failed` and
  `Setup::step`.
- New: `WakeCreate`, `WakeAnswer`, `WakeAnswered`, `WakeSettings`, `WakeSettingsView`,
  `MutedSilicon`, `WakeRequest`, `HostDevice`, `TingRegistration`, `DeviceStopped`, `TeamReach`,
  `TeamSilicons`, `SetupRetryInput` and `RetryResult`.
- New open enums: `SleepState`, `TingStatus`, `TingDelivery`, `WakeState`, `WakeEndReason`,
  `DeviceNotice`, `WakeAnswerKind`, `RequestRoute`, `InUseIndicator` (`#[non_exhaustive]`,
  default `Shown`), and `frames::WakeEnd`. Each has `ALL`,
  `as_str` and `parse`.

### Other

- `ting`: Extend's Ting types (`device.requested`, `device.wake_requested`, `device.woken`,
  `device.wake_declined`), `register_command`, the idempotency keys, and the `WokenBy` and
  `WakeNow` values.
- Constants: `WAKE_REQUEST_TTL_S`, `WAKE_ASK_AGAIN_AFTER_S`, `WAKE_ALERT_EVERY_S`,
  `WAKE_TING_EVERY_S`, `WAKE_TINGS_PER_CARBON_PER_HOUR`, `WAKE_NOTE_MAX_CHARS`,
  `REQUEST_TO_HIDDEN`, `REQUEST_FROM_HIDDEN`, `SIDE_TAG_LEN`, `SETUP_RETRY_EVERY_S` and
  `TERMINAL_NOT_SHARED_REASON`.
- `ids::DeviceCredential`.
- Documentation says "the device engine" where it said agent-device.

## 1.0.0

First release.
