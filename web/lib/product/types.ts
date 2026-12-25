export interface Account { uuid: string; id: string; type: "carbon" | "silicon"; display_name?: string }

export type DeviceKind = "computer" | "phone" | "tablet" | "tv";

export interface Device {
  device_id: string;
  name: string;
  os: string;
  kind: DeviceKind;
  owner: Account;
  organization?: { id: string; team_ids: string[]; can_manage: boolean };
  state: string;
  online: boolean;
  awake?: boolean;
  last_seen_at?: string;
  in_use?: { silicon_id: string; session_id: string; since: string };
  in_use_by_other?: boolean;
  in_use_by_other_carried?: boolean;
  in_use_indicator?: "shown" | "hidden";
  pair_ttl_days?: number;
  days_left?: number;
  version: number;
  removed_at?: string;
  wake_muted?: boolean;
  capabilities?: string[];
  missing?: { capability: string; reason: string }[];
  app_version?: string;
  engine_version?: string;
  host_device_id?: string;
}

export interface Page<T> { items: T[]; next_cursor?: string | null }
export interface Grant { device_id: string; device_name?: string; silicon_id: string; silicon_uuid?: string; granted_by: string; granted_at: string; wake_muted?: boolean }
export interface Session { session_id: string; device_id: string; silicon_id: string; state: string; started_at: string; ended_at?: string; end_reason?: string; command_count?: number }
export interface Activity { id: string; at: string; actor: Account; action: string; command?: string; outcome?: string }
export interface FileInfo { file_id: string; name: string; kind: string; content_type: string; size_bytes: number; permanent: boolean; self_destruct_at?: string }
export interface Setup { state: string; steps: { key: string; title: string; status: string; help?: string | null; error?: string | null; input?: string | null }[] }
export interface Silicon extends Account { looked_after?: boolean; granted_by_you?: number; running_sessions?: number; grants?: number }
export interface Wake { wake_id: string; device_id: string; from: string; reason: string; state: string; expires_at: string; device_notice: string; device_notice_note?: string }
export interface Request { request_id: string; device_id: string; from: string; to: string; reason: string; created_at: string; delivery: string; last_error?: string }

/** The caller's organizations, and the teams in them a device can be shared with. */
export interface OrganizationContext {
  organizations: { org_id: string; name: string; capabilities: { admin: boolean; owner: boolean } }[];
  share_targets: { org_id: string; type: string; id: string; name: string }[];
}
