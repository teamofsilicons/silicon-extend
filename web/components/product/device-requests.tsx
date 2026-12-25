"use client";

/** Requests about one device: to wake it, and to use it while someone else is. */
import { useState } from "react";
import { BellRing, Inbox } from "lucide-react";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { Box, Section } from "@/components/foundation/layout/layout";
import { words } from "@/lib/product/devices";
import type { Device, Request, Wake } from "@/lib/product/types";
import { call, List, ResourceError, useAction, useList } from "./common";
import { PersonRow } from "./people";
import { RequestRow } from "./records";
import styles from "./form.module.css";

/** For whoever manages the device: answer them. */
export function DeviceRequests({ root, muted }: { root: string; muted: boolean }) {
  const wakes = useList<Wake>(`${root}/wake-requests?state=all`);
  const requests = useList<Request>(`${root}/requests`);
  const action = useAction();
  const answer = (wake: Wake, reply: "woken" | "declined") => void action.run("Wake request answered", () => call(`${root}/wake-requests/answer`, { method: "POST", body: { type: "wake_answer", data: { answer: reply, wake_ids: [wake.wake_id] } } }));
  return (
    <>
      <Section
        title="To wake it"
        description={muted ? "Muted: Silicons cannot ask you to wake this device." : "A Silicon asks when it needs this device and finds it asleep."}
        actions={<Button variant="secondary" size="sm" disabled={action.pending !== null} loading={action.pending === "Wake settings saved"} onClick={() => void action.run("Wake settings saved", () => call(`${root}/wake-settings`, { method: "PUT", body: { type: "wake_settings", data: { muted: !muted } } }))}>{muted ? "Allow wake requests" : "Mute wake requests"}</Button>}
      >
        <ResourceError error={action.error} />
        <List query={wakes} empty={{ icon: <BellRing strokeWidth={1.5} />, title: "No wake requests", description: "They appear here and as a notification on the device." }}>
          {wake => (
            <PersonRow key={wake.wake_id} id={wake.from} detail={`${words(wake.state)} · ${wake.device_notice_note || words(wake.device_notice)}`} note={wake.reason}>
              {wake.state === "open" ? (
                <>
                  <Button size="sm" disabled={action.pending !== null} onClick={() => answer(wake, "woken")}>It’s awake</Button>
                  <Button size="sm" variant="secondary" disabled={action.pending !== null} onClick={() => answer(wake, "declined")}>Decline</Button>
                </>
              ) : null}
            </PersonRow>
          )}
        </List>
      </Section>
      <Section title="To use it">
        <List query={requests} empty={{ icon: <Inbox strokeWidth={1.5} />, title: "No requests", description: "A Silicon can ask for this device while another one is using it." }}>
          {request => <RequestRow key={request.request_id} request={request} />}
        </List>
      </Section>
    </>
  );
}

/** For whoever may only use the device: ask, and see what was asked. */
export function MemberRequests({ device, root }: { device: Device; root: string }) {
  const wakes = useList<Wake>(`${root}/wake-requests`);
  const requests = useList<Request>(`/api/v2/requests?device_id=${device.device_id}`);
  const action = useAction();
  const [reason, setReason] = useState("");
  const busy = Boolean(device.in_use || device.in_use_by_other);
  const ask = async () => {
    await call(`${root}/${busy ? "requests" : "wake-requests"}`, { method: "POST", idempotencyKey: true, body: { type: busy ? "request" : "wake_request", data: { reason } } });
    setReason("");
  };
  return (
    <>
      <ResourceError error={action.error} />
      {busy || !device.online || device.awake !== true ? (
        <Section title={busy ? "Ask to use it" : "Ask to wake it"}>
          <Box>
            <form className={styles.form} onSubmit={event => { event.preventDefault(); void action.run("Request sent", ask); }}>
              <Input label="Reason" required maxLength={300} value={reason} onChange={event => setReason(event.target.value)} />
              <Button type="submit" disabled={!reason.trim()} loading={action.pending === "Request sent"}>{busy ? "Request device use" : "Ask to wake device"}</Button>
            </form>
          </Box>
        </Section>
      ) : null}
      <Section title="Wake requests">
        <List query={wakes} empty={{ icon: <BellRing strokeWidth={1.5} />, title: "No wake requests", description: "Ask for this device to be woken when it is asleep." }}>
          {wake => (
            <PersonRow key={wake.wake_id} id={wake.from} detail={words(wake.state)} note={wake.reason}>
              {wake.state === "open" ? <Button variant="ghost" size="sm" disabled={action.pending !== null} onClick={() => void action.run("Request withdrawn", () => call(`${root}/wake-requests/${wake.wake_id}`, { method: "DELETE" }))}>Withdraw request</Button> : null}
            </PersonRow>
          )}
        </List>
      </Section>
      <Section title="Requests to use it">
        <List query={requests} empty={{ icon: <Inbox strokeWidth={1.5} />, title: "No requests", description: "Ask for this device while someone else is using it." }}>
          {request => <RequestRow key={request.request_id} request={request} />}
        </List>
      </Section>
    </>
  );
}
