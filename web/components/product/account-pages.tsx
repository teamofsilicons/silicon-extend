"use client";

/** The pages about the account rather than one device: its Silicons, its requests and its settings. */
import { useState } from "react";
import { Bell, BellOff, Bot, CircleUserRound, MonitorSmartphone } from "lucide-react";
import { Avatar } from "@teamofsilicons/silicon-ui/avatar";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Textarea } from "@teamofsilicons/silicon-ui/textarea";
import { Box, LinkRow, Page, Row, Rows, Section, Tile } from "@/components/foundation/layout/layout";
import { RowsSkeleton } from "@/components/foundation/feedback/page-skeleton";
import { plural } from "@/lib/format";
import type { Account, Grant, Silicon } from "@/lib/product/types";
import { call, Hold, List, ResourceError, useAction, useList, useResource } from "./common";
import { PersonName } from "./people";
import { Files, RequestsList, Sessions } from "./records";
import styles from "./form.module.css";

export function Silicons() {
  const silicons = useList<Silicon>("/api/v2/silicons");
  return (
    <Page title="Your Silicons">
      <Section title="Silicons" description="The ones you look after, and the ones you gave access to a device.">
        <List query={silicons} empty={{ icon: <Bot strokeWidth={1.5} />, title: "No Silicons yet", description: "A Silicon appears here once it signs in to Extend or you give it access to a device." }}>
          {silicon => (
            <LinkRow
              key={silicon.uuid}
              href={`/silicons/${encodeURIComponent(silicon.id)}`}
              lead={<Avatar name={silicon.display_name || silicon.id} size="sm" aria-hidden="true" />}
              title={silicon.display_name || silicon.id}
              detail={`${silicon.id} · ${plural(silicon.running_sessions ?? 0, "running session")} · access to ${plural(silicon.grants ?? silicon.granted_by_you ?? 0, "device")}`}
            />
          )}
        </List>
      </Section>
    </Page>
  );
}

export function SiliconDetail({ id }: { id: string }) {
  const path = `/api/v2/silicons/${encodeURIComponent(id)}`;
  const silicon = useResource<Silicon>(path);
  const grants = useList<Grant>(`${path}/grants`);
  const action = useAction();
  const mine = `silicon=${encodeURIComponent(id)}`;
  return (
    <Page title={silicon.data?.display_name || id} parent={{ label: "Your Silicons", href: "/silicons" }}>
      <ResourceError error={silicon.error} retry={() => void silicon.refetch()} />
      <ResourceError error={action.error} />
      <Section title="Devices it can use" description={`Sessions always run as ${id} itself.`}>
        <List query={grants} empty={{ icon: <MonitorSmartphone strokeWidth={1.5} />, title: "No device access", description: "Give it access from a device’s Access tab." }}>
          {grant => (
            <Row key={grant.device_id} lead={<Tile><MonitorSmartphone strokeWidth={2} /></Tile>} title={grant.device_name || grant.device_id} detail={<>Access from <PersonName id={grant.granted_by} /></>}>
              <Hold action={action} label="Hold to renounce access" onConfirm={() => void action.run("Access renounced", () => call(`${path}/grants/${grant.device_id}`, { method: "DELETE" }))} />
            </Row>
          )}
        </List>
      </Section>
      {silicon.data?.looked_after ? <><Sessions query={mine} /><Files query={mine} /><RequestsList query={mine} /></> : null}
    </Page>
  );
}

export function Requests() {
  return <Page title="Requests"><RequestsList /></Page>;
}

export function Settings({ me, accountsUrl }: { me: Account; accountsUrl: string }) {
  const settings = useResource<{ ting_enabled: boolean }>("/api/v2/accounts");
  const action = useAction();
  const [message, setMessage] = useState("");
  const report = async () => {
    await call("/api/v2/reports", { method: "POST", body: { type: "report", data: { message, client_version: "web-4.0.0" } }, idempotencyKey: true });
    setMessage("");
  };
  const on = settings.data?.ting_enabled;
  return (
    <Page title="Settings">
      <Section title="Account">
        <Rows>
          <LinkRow href={accountsUrl} lead={<Tile><CircleUserRound strokeWidth={2} /></Tile>} title={me.display_name || me.id} detail={`${me.id} · Name, photo and sign-in are on Silicon Accounts`} />
        </Rows>
        <p className={styles.note}>Signing out ends the sessions running on devices you gave access to.</p>
      </Section>
      <Section title="Notifications">
        <ResourceError error={settings.error} retry={() => void settings.refetch()} />
        {settings.data ? (
          <Rows>
            <Row lead={<Tile>{on ? <Bell strokeWidth={2} /> : <BellOff strokeWidth={2} />}</Tile>} title="Ting" detail={on ? "Extend can tell you about requests through Ting." : "Off for now. Requests still show here, in the command line and on the device."}>
              {on ? <Button variant="secondary" size="sm" disabled={action.pending !== null} loading={action.pending === "Notifications enabled"} onClick={() => void action.run("Notifications enabled", () => call("/api/v2/ting-registration", { method: "PUT" }))}>Enable notifications</Button> : null}
            </Row>
          </Rows>
        ) : settings.error ? null : <RowsSkeleton rows={1} />}
      </Section>
      <Section title="Report a problem">
        <Box>
          <form className={styles.form} onSubmit={event => { event.preventDefault(); void action.run("Report sent", report); }}>
            <Textarea label="What happened?" required value={message} onChange={event => setMessage(event.target.value)} />
            <Button type="submit" loading={action.pending === "Report sent"}>Send report</Button>
          </form>
        </Box>
        <ResourceError error={action.error} />
      </Section>
    </Page>
  );
}
