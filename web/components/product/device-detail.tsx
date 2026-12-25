"use client";

/** One device: what it is doing now, then its settings, access, sessions, recordings, activity and requests. */
import Link from "next/link";
import { useState } from "react";
import { useRouter } from "next/navigation";
import { CircleCheck, CircleDashed, CircleX, Hand, Hourglass } from "lucide-react";
import { Badge } from "@teamofsilicons/silicon-ui/badge";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Checkbox } from "@teamofsilicons/silicon-ui/checkbox";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@teamofsilicons/silicon-ui/tabs";
import { RowsSkeleton } from "@/components/foundation/feedback/page-skeleton";
import { Box, Page, Row, Rows, Section, Tile } from "@/components/foundation/layout/layout";
import { LocalTime } from "@/components/foundation/time/local-time";
import { useAccount } from "@/lib/client/session";
import { plural } from "@/lib/format";
import { canManage, osName, words } from "@/lib/product/devices";
import type { Device, Session, Setup } from "@/lib/product/types";
import { call, Hold, ResourceError, useAction, useResource, type Action } from "./common";
import { OrganizationAccess, PersonalAccess } from "./device-access";
import { DeviceRequests, MemberRequests } from "./device-requests";
import { DeviceIcon, StatusBadge } from "./devices";
import { PersonRow } from "./people";
import { ActivityFeed, Files, Sessions } from "./records";
import styles from "./form.module.css";
import tabs from "./device-detail.module.css";

export function DeviceDetail({ initial }: { initial: Device }) {
  const root = `/api/v2/devices/${initial.device_id}`;
  const account = useAccount();
  const query = useResource<Device>(root, initial);
  const device = query.data ?? initial;
  const manages = canManage(device, account.uuid);
  const byDevice = `device_id=${device.device_id}`;
  const panels = [
    { key: "overview", label: "Overview", panel: manages ? <ManageDevice device={device} root={root} /> : <Abilities device={device} /> },
    manages && { key: "access", label: "Access", panel: device.organization ? <OrganizationAccess device={device} organization={device.organization} /> : <PersonalAccess root={root} /> },
    { key: "sessions", label: "Sessions", panel: <Sessions query={byDevice} /> },
    { key: "recordings", label: "Recordings", panel: <Files query={byDevice} /> },
    manages && { key: "activity", label: "Activity", panel: <ActivityFeed root={root} /> },
    { key: "requests", label: "Requests", panel: manages ? <DeviceRequests root={root} muted={device.wake_muted ?? false} /> : <MemberRequests device={device} root={root} /> },
  ].filter(tab => tab !== false);

  return (
    <Page title={device.name} parent={{ label: "Devices", href: "/devices" }}>
      <ResourceError error={query.error} />
      <Now device={device} root={root} manages={manages} />
      <Tabs defaultValue="overview">
        <TabsList aria-label="Device details">
          {panels.map(({ key, label }) => <TabsTrigger key={key} value={key}>{label}</TabsTrigger>)}
        </TabsList>
        {panels.map(({ key, panel }) => <TabsContent key={key} value={key} className={tabs.panel}>{panel}</TabsContent>)}
      </Tabs>
    </Page>
  );
}

/** What the device is, whether it is reachable, and who is using it. */
function Now({ device, root, manages }: { device: Device; root: string; manages: boolean }) {
  const account = useAccount();
  const action = useAction();
  const mine = device.in_use?.silicon_id === account.id ? device.in_use.session_id : undefined;
  const canUse = (device.organization !== undefined || account.kind === "silicon") && !device.removed_at;
  const stop = manages ? <Hold action={action} label="Hold to stop session" onConfirm={() => void action.run("Session stopped", () => call(`${root}/stop`, { method: "POST" }))} /> : null;
  return (
    <>
      <Rows>
        <Row
          lead={<Tile><DeviceIcon kind={device.kind} /></Tile>}
          title={osName(device.os)}
          detail={<>{device.online ? "Online now" : device.last_seen_at ? <LocalTime prefix="Last seen " value={device.last_seen_at} /> : "Has not connected yet"}{device.organization ? ` · Shared by ${device.organization.id}` : manages ? null : ` · Paired by ${device.owner.id}`}</>}
        >
          <StatusBadge device={device} />
        </Row>
        {device.in_use ? (
          <PersonRow id={device.in_use.silicon_id} detail={<LocalTime prefix="Using this device since " value={device.in_use.since} format="datetime" />}>{stop}</PersonRow>
        ) : device.in_use_by_other ? (
          <Row lead={<Tile><Hand strokeWidth={2} /></Tile>} title="In use through another pairing" detail={device.in_use_by_other_carried ? "Stop this session from the computer that carries this device." : undefined}>{stop}</Row>
        ) : null}
        {canUse ? (
          <Row title="Use this device" detail={mine ? "Your session is open." : "Start a session to work on it yourself."}>
            {mine ? (
              <>
                <Button size="sm" variant="secondary" disabled={action.pending !== null} loading={action.pending === "Screenshot saved to Recordings"} onClick={() => void action.run("Screenshot saved to Recordings", () => call(`/api/v2/sessions/${mine}/commands`, { method: "POST", body: { type: "command", data: { command: "screenshot", args: [] } } }))}>Take screenshot</Button>
                <Button size="sm" variant="secondary" disabled={action.pending !== null} loading={action.pending === "Session ended"} onClick={() => void action.run("Session ended", () => call(`/api/v2/sessions/${mine}/end`, { method: "POST" }))}>End my session</Button>
              </>
            ) : (
              <Button size="sm" disabled={!device.online || device.state !== "ready" || Boolean(device.in_use || device.in_use_by_other)} loading={action.pending !== null} onClick={() => void action.run("Session started", () => call<Session>("/api/v2/sessions", { method: "POST", idempotencyKey: true, body: { type: "session", data: { device_id: device.device_id } } }))}>Start session</Button>
            )}
          </Row>
        ) : null}
      </Rows>
      <ResourceError error={action.error} />
    </>
  );
}

function Abilities({ device }: { device: Device }) {
  return (
    <Section title="What it can do">
      <Box>
        {device.capabilities?.length ? <div className={styles.badges}>{device.capabilities.map(capability => <Badge key={capability}>{words(capability)}</Badge>)}</div> : <p className={styles.note}>This appears once the device connects.</p>}
        {device.missing?.map(({ capability, reason }) => <p key={capability} className={styles.note}>{words(capability)}: {reason}</p>)}
        {device.app_version || device.engine_version ? <p className={styles.note}>App {device.app_version ?? "unknown"} · Engine {device.engine_version ?? "unknown"}</p> : null}
        {device.host_device_id ? <p><Link href={`/devices/${device.host_device_id}`}>Open the computer it connects through</Link></p> : null}
      </Box>
    </Section>
  );
}

function ManageDevice({ device, root }: { device: Device; root: string }) {
  const action = useAction();
  return (
    <>
      <ResourceError error={action.error} />
      {device.state === "setup" ? <SetupSteps root={root} /> : null}
      <DeviceSettings device={device} root={root} action={action} />
      <Abilities device={device} />
      <Pairing device={device} root={root} action={action} />
    </>
  );
}

function DeviceSettings({ device, root, action }: { device: Device; root: string; action: Action }) {
  // The device's own values until someone types. The version is the one they started from, so a change made elsewhere
  // meanwhile is refused by the service instead of overwritten.
  const [draft, setDraft] = useState<{ name: string; days: string; banner: boolean; version: number } | null>(null);
  const form = draft ?? { name: device.name, days: String(device.pair_ttl_days ?? 14), banner: device.in_use_indicator !== "hidden", version: device.version };
  const edit = (change: Partial<typeof form>) => setDraft({ ...form, ...change });
  const save = async () => {
    await call(root, { method: "PATCH", body: { type: "device", data: { name: form.name, pair_ttl_days: Number(form.days), in_use_indicator: form.banner ? "shown" : "hidden" } }, headers: { "If-Match": `"${form.version}"` } });
    setDraft(null);
  };
  return (
    <Section title="Settings">
      <Box>
        <form className={styles.form} onSubmit={event => { event.preventDefault(); void action.run("Device settings saved", save); }}>
          <Input required maxLength={64} label="Device name" value={form.name} onChange={event => edit({ name: event.target.value })} />
          <Input required label="Pairing lifetime in days" type="number" min={1} max={30} value={form.days} onChange={event => edit({ days: event.target.value })} />
          <Checkbox label="Show a banner while a Silicon is using this device" checked={form.banner} onCheckedChange={checked => edit({ banner: checked === true })} />
          <div className={styles.actions}>
            <Button type="submit" loading={action.pending === "Device settings saved"} disabled={Boolean(device.removed_at)}>Save settings</Button>
            {draft ? <Button variant="ghost" onClick={() => setDraft(null)}>Cancel changes</Button> : null}
          </div>
        </form>
      </Box>
    </Section>
  );
}

function Pairing({ device, root, action }: { device: Device; root: string; action: Action }) {
  const router = useRouter();
  const remove = async () => {
    await call(root, { method: "DELETE", headers: { "If-Match": `"${device.version}"` } });
    router.push("/devices");
  };
  return (
    <Section title="Pairing">
      <Rows>
        <Row title={device.removed_at ? "Removed" : device.days_left === undefined ? "Paired" : `${plural(device.days_left, "day")} left`} detail="Removing this device ends the access you gave to it.">
          <Hold action={action} label="Hold to remove device" disabled={Boolean(device.removed_at)} onConfirm={() => void action.run("Device removed", remove)} />
        </Row>
      </Rows>
    </Section>
  );
}

const STEP_ICONS: Record<string, typeof CircleCheck> = { done: CircleCheck, failed: CircleX, needs_carbon: Hand, in_progress: Hourglass };

function SetupSteps({ root }: { root: string }) {
  const setup = useResource<Setup>(`${root}/setup`);
  const [code, setCode] = useState("");
  const action = useAction();
  const steps = setup.data?.steps;
  return (
    <Section title="Finish setting it up">
      <ResourceError error={setup.error} retry={() => void setup.refetch()} />
      <ResourceError error={action.error} />
      {steps ? (
        <Rows>
          {steps.map(step => {
            const Icon = STEP_ICONS[step.status] ?? CircleDashed;
            return (
              <Row key={step.key} lead={<Tile><Icon strokeWidth={2} /></Tile>} title={step.title} detail={step.status === "needs_carbon" ? "Needs you" : words(step.status)} note={step.help || step.error ? <>{step.help} {step.error ? <span className={tabs.problem}>{step.error}</span> : null}</> : undefined}>
                {step.status === "failed" ? <Button variant="secondary" size="xs" disabled={action.pending !== null} aria-label={`Retry ${step.title}`} onClick={() => void action.run("Trying that step again", () => call(`${root}/setup/retry`, { method: "POST", body: { type: "setup_retry", data: { step: step.key } } }))}>Retry</Button> : null}
              </Row>
            );
          })}
        </Rows>
      ) : setup.error ? null : <RowsSkeleton />}
      {steps?.some(step => step.input) ? (
        <Box>
          <form className={styles.form} onSubmit={event => { event.preventDefault(); void action.run("Code sent", async () => { await call(`${root}/setup/code`, { method: "POST", body: { type: "setup_code", data: { code } } }); setCode(""); }); }}>
            <Input label="Code shown on the device" required autoComplete="off" value={code} onChange={event => setCode(event.target.value)} />
            <Button type="submit" loading={action.pending === "Code sent"}>Send code</Button>
          </form>
        </Box>
      ) : null}
    </Section>
  );
}
