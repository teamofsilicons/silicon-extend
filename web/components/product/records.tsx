"use client";

/** What happened, as lists: sessions, recordings and files, a device's activity, and requests to use one. */
import Link from "next/link";
import { Activity as ActivityIcon, File, Film, Image as ImageIcon, Inbox, MonitorPlay, Volume2 } from "lucide-react";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { ButtonLink } from "@teamofsilicons/silicon-ui/button-link";
import { Row, Section, Tile } from "@/components/foundation/layout/layout";
import { LocalTime } from "@/components/foundation/time/local-time";
import { plural } from "@/lib/format";
import { words } from "@/lib/product/devices";
import type { Activity, FileInfo, Request, Session } from "@/lib/product/types";
import { call, Hold, List, ResourceError, useAction, useList } from "./common";
import { PersonRow } from "./people";
import styles from "./records.module.css";

export function Sessions({ query }: { query: string }) {
  const sessions = useList<Session>(`/api/v2/sessions?${query}`);
  const action = useAction();
  return (
    <Section title="Sessions">
      <ResourceError error={action.error} />
      <List query={sessions} empty={{ icon: <MonitorPlay strokeWidth={1.5} />, title: "No sessions yet", description: "A session appears here when a Silicon uses a device." }}>
        {session => (
          <PersonRow
            key={session.session_id}
            id={session.silicon_id}
            detail={<>{words(session.state)} · {plural(session.command_count ?? 0, "command")} · <LocalTime value={session.started_at} />{session.end_reason ? ` · ${words(session.end_reason)}` : null}</>}
          >
            {session.state === "ended" ? null : <Hold action={action} label="Hold to end session" onConfirm={() => void action.run("Session ended", () => call(`/api/v2/sessions/${session.session_id}/end`, { method: "POST" }))} />}
          </PersonRow>
        )}
      </List>
    </Section>
  );
}

const contentOf = (file: FileInfo) => `/api/api/v2/files/${file.file_id}/content`;
const sizeOf = (bytes: number) => (bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`);

function FileIcon({ type }: { type: string }) {
  const Icon = type.startsWith("image/") ? ImageIcon : type.startsWith("video/") ? Film : type.startsWith("audio/") ? Volume2 : File;
  return <Tile><Icon strokeWidth={2} /></Tile>;
}

function Preview({ file }: { file: FileInfo }) {
  /* eslint-disable-next-line @next/next/no-img-element -- Captures stream through the signed-in, same-origin proxy. */
  if (file.content_type.startsWith("image/")) return <img className={styles.media} src={contentOf(file)} alt={file.name} loading="lazy" decoding="async" />;
  if (file.content_type.startsWith("video/")) return <video className={styles.media} controls preload="metadata" src={contentOf(file)} aria-label={file.name} />;
  if (file.content_type.startsWith("audio/")) return <audio className={styles.audio} controls preload="none" src={contentOf(file)} aria-label={file.name} />;
  return null;
}

export function Files({ query }: { query: string }) {
  const files = useList<FileInfo>(`/api/v2/files?${query}`);
  const action = useAction();
  return (
    <Section title="Recordings and files">
      <ResourceError error={action.error} />
      <List query={files} empty={{ icon: <Film strokeWidth={1.5} />, title: "No recordings yet", description: "Recordings and captures appear here after a session makes them." }}>
        {file => (
          <Row
            key={file.file_id}
            lead={<FileIcon type={file.content_type} />}
            title={file.name}
            detail={<>{words(file.kind)} · {sizeOf(file.size_bytes)} · {file.permanent ? "Kept" : file.self_destruct_at ? <LocalTime prefix="Expires " value={file.self_destruct_at} format="datetime" /> : "Expires automatically"}</>}
            note={/^(image|video|audio)\//.test(file.content_type) ? <Preview file={file} /> : undefined}
          >
            {file.permanent ? null : <Button variant="secondary" size="xs" disabled={action.pending !== null} onClick={() => void action.run("File kept", () => call(`/api/v2/files/${file.file_id}/keep`, { method: "POST" }))}>Keep file</Button>}
            <ButtonLink variant="secondary" size="xs" href={contentOf(file)} download={file.name}>Download</ButtonLink>
          </Row>
        )}
      </List>
    </Section>
  );
}

export function ActivityFeed({ root }: { root: string }) {
  const activity = useList<Activity>(`${root}/activity`);
  return (
    <Section title="Activity">
      <List query={activity} empty={{ icon: <ActivityIcon strokeWidth={1.5} />, title: "No activity yet", description: "Everything done on this device is listed here." }}>
        {entry => (
          <PersonRow
            key={entry.id}
            id={entry.actor.id}
            name={entry.actor.display_name}
            detail={<>{[words(entry.action), entry.outcome && words(entry.outcome)].filter(Boolean).join(" · ")} · <LocalTime value={entry.at} format="datetime" /></>}
            note={entry.command ? <code>{entry.command}</code> : undefined}
          />
        )}
      </List>
    </Section>
  );
}

export function RequestRow({ request, children }: { request: Request; children?: React.ReactNode }) {
  return (
    <PersonRow
      id={request.from}
      detail={<>{words(request.delivery)} · <LocalTime value={request.created_at} /></>}
      note={<>{request.reason}{request.delivery !== "delivered" && request.last_error ? <span className={styles.problem}>{request.last_error}</span> : null}</>}
    >
      {children}
    </PersonRow>
  );
}

export function RequestsList({ query = "", title = "Requests to use a device" }: { query?: string; title?: string }) {
  const requests = useList<Request>(`/api/v2/requests?${query}`);
  return (
    <Section title={title}>
      <List query={requests} empty={{ icon: <Inbox strokeWidth={1.5} />, title: "No requests yet", description: "Requests to wake a device are on that device’s own page." }}>
        {request => (
          <RequestRow key={request.request_id} request={request}>
            <ButtonLink as={Link} variant="secondary" size="xs" href={`/devices/${request.device_id}`}>Open device</ButtonLink>
          </RequestRow>
        )}
      </List>
    </Section>
  );
}
