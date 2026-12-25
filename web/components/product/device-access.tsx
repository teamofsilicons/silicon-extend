"use client";

/** Who can use a device: named Silicons on a Carbon's own device, whole teams on an organization's. */
import Link from "next/link";
import { useState } from "react";
import { UserRoundPlus } from "lucide-react";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { RowsSkeleton } from "@/components/foundation/feedback/page-skeleton";
import { Box, Section } from "@/components/foundation/layout/layout";
import { LocalTime } from "@/components/foundation/time/local-time";
import type { Device, Grant } from "@/lib/product/types";
import { call, Hold, List, ResourceError, useAction, useList } from "./common";
import { Teams, useOrganizations } from "./organizations";
import { PersonPicker, PersonRow, type Person } from "./people";
import styles from "./form.module.css";

export function PersonalAccess({ root }: { root: string }) {
  const grants = useList<Grant>(`${root}/access`);
  const action = useAction();
  const [person, setPerson] = useState<Person | null>(null);
  const grant = async () => {
    if (!person) return;
    await call(`${root}/access/${encodeURIComponent(person.uuid)}`, { method: "PUT" });
    setPerson(null);
  };
  return (
    <>
      <Section title="Give access" description="Choose a Silicon that may start sessions on this device.">
        <Box>
          <form className={styles.form} onSubmit={event => { event.preventDefault(); void action.run("Access granted", grant); }}>
            <PersonPicker label="Silicon id" kind="silicon" value={person} onChange={setPerson} />
            <Button type="submit" disabled={!person} loading={action.pending === "Access granted"}>Grant access</Button>
          </form>
        </Box>
        <ResourceError error={action.error} />
      </Section>
      <Section title="Silicons with access">
        <List query={grants} empty={{ icon: <UserRoundPlus strokeWidth={1.5} />, title: "No one has access", description: "Give a Silicon access above and it is listed here." }}>
          {entry => (
            <PersonRow key={entry.silicon_id} id={entry.silicon_uuid || entry.silicon_id} name={entry.silicon_id} detail={<LocalTime prefix="Since " value={entry.granted_at} format="date" />}>
              <Button variant="ghost" size="sm" disabled={action.pending !== null} onClick={() => void action.run("Wake settings saved", () => call(`${root}/wake-settings`, { method: "PUT", body: { type: "wake_settings", data: { silicon_id: entry.silicon_id, muted: !entry.wake_muted } } }))}>{entry.wake_muted ? "Allow wake requests" : "Mute wake requests"}</Button>
              <Hold action={action} label="Hold to revoke access" onConfirm={() => void action.run("Access revoked", () => call(`${root}/access/${encodeURIComponent(entry.silicon_id)}`, { method: "DELETE" }))} />
            </PersonRow>
          )}
        </List>
      </Section>
    </>
  );
}

export function OrganizationAccess({ device, organization }: { device: Device; organization: NonNullable<Device["organization"]> }) {
  const context = useOrganizations();
  const action = useAction();
  // The version is the one the edit started from, so teams changed elsewhere meanwhile are not overwritten.
  const [draft, setDraft] = useState<{ teams: string[]; version: number } | null>(null);
  if (device.host_device_id) {
    return <Section title="Team access"><Box><p>The same teams as <Link href={`/devices/${device.host_device_id}`}>the computer it connects through</Link>.</p></Box></Section>;
  }
  const selected = draft?.teams ?? organization.team_ids;
  const save = async () => {
    await call(`/api/v2/devices/${device.device_id}/teams`, { method: "PUT", headers: { "If-Match": `"${draft?.version ?? device.version}"` }, body: { type: "team_access", data: { team_ids: selected } } });
    setDraft(null);
  };
  return (
    <Section title="Team access" description="Every Carbon and Silicon in a chosen team can use this device.">
      <ResourceError error={context.error} />
      <ResourceError error={action.error} />
      {context.data ? (
        <Box>
          <form className={styles.form} onSubmit={event => { event.preventDefault(); void action.run("Team access saved", save); }}>
            <Teams context={context.data} organization={organization.id} selected={selected} onChange={teams => setDraft({ teams, version: draft?.version ?? device.version })} />
            <div className={styles.actions}>
              <Button type="submit" disabled={!draft} loading={action.pending !== null}>Save team access</Button>
              {draft ? <Button variant="ghost" onClick={() => setDraft(null)}>Cancel changes</Button> : null}
            </div>
          </form>
        </Box>
      ) : context.error ? null : <RowsSkeleton rows={2} />}
    </Section>
  );
}
