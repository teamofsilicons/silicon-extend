"use client";

/** Add a device: pair one by its code, or attach an iPhone, iPad or TV to a computer that is already paired. */
import { useState } from "react";
import { useRouter } from "next/navigation";
import { Download } from "lucide-react";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Checkbox } from "@teamofsilicons/silicon-ui/checkbox";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { RadioCards } from "@teamofsilicons/silicon-ui/radio-cards";
import { Select } from "@teamofsilicons/silicon-ui/select";
import { Box, LinkRow, Page, Rows, Section, Tile } from "@/components/foundation/layout/layout";
import { useAccount } from "@/lib/client/session";
import { HOSTED_OS, osName } from "@/lib/product/devices";
import type { Device, Page as Paged } from "@/lib/product/types";
import { call, ResourceError, useAction, useResource } from "./common";
import { managed, Teams, useOrganizations } from "./organizations";
import styles from "./form.module.css";

/** Select cannot hold an empty value, so "my own account" has a name. */
const PERSONAL = "personal";

export function AddDevice() {
  const account = useAccount();
  const router = useRouter();
  const organizations = useOrganizations();
  const devices = useResource<Paged<Device>>("/api/v2/devices?scope=all&limit=100");
  const action = useAction();
  const [owner, setOwner] = useState(account.kind === "carbon" ? PERSONAL : "");
  const [teams, setTeams] = useState<string[]>([]);
  const [method, setMethod] = useState("code");
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const [days, setDays] = useState("14");
  const [banner, setBanner] = useState(true);
  const [host, setHost] = useState("");
  const [os, setOs] = useState("ios");
  const [address, setAddress] = useState("");
  // Kept when pairing worked and the settings after it did not, so trying again only finishes the settings.
  const [paired, setPaired] = useState<Device | null>(null);

  const organization = owner === PERSONAL ? "" : owner;
  const byCode = method === "code";
  const choices = managed(organizations.data);
  const computers = devices.data?.items.filter(device => device.kind === "computer" && !device.removed_at && (organization ? device.organization?.id === organization && device.organization.can_manage : !device.organization && device.owner.uuid === account.uuid)) ?? [];

  const finish = async () => {
    let device = paired;
    if (!device) {
      const shared = { name, pair_ttl_days: Number(days) };
      device = byCode
        ? await call<Device>("/api/v2/pairings", { method: "POST", body: { type: "pairing", data: { ...shared, pairing_code: code.trim(), ...(organization ? { organization_id: organization, team_ids: teams } : {}) } }, idempotencyKey: true })
        : await call<Device>(`/api/v2/devices/${host}/attachments`, { method: "POST", body: { type: "attachment", data: { ...shared, os, ...(address ? { address } : {}) } }, idempotencyKey: true });
      setPaired(device);
    }
    if (!banner) await call(`/api/v2/devices/${device.device_id}`, { method: "PATCH", body: { type: "device", data: { in_use_indicator: "hidden" } }, headers: { "If-Match": `"${device.version}"` } });
    router.push(`/devices/${device.device_id}`);
  };

  return (
    <Page title="Add a device" parent={{ label: "Devices", href: "/devices" }}>
      <Rows>
        <LinkRow href="/downloads" lead={<Tile><Download strokeWidth={2} /></Tile>} title="Get the device apps" detail="Install Extend on your computer or Android device and open it to see a pairing code. An iPhone, iPad or TV connects through a computer you already paired." />
      </Rows>
      <Section title="Pair the device">
        <Box>
          <form className={styles.form} onSubmit={event => { event.preventDefault(); void action.run("Device paired", finish); }}>
            <ResourceError error={organizations.error} />
            {choices.length || account.kind === "silicon" ? (
              <Select
                label="Device owner"
                placeholder="Choose an organization"
                required
                disabled={paired !== null}
                value={owner}
                onValueChange={value => { setOwner(value); setTeams([]); setHost(""); }}
                options={[...(account.kind === "carbon" ? [{ value: PERSONAL, label: "Me" }] : []), ...choices.map(({ org_id, name: label }) => ({ value: org_id, label }))]}
              />
            ) : null}
            {organization && byCode && organizations.data && !paired ? <Teams context={organizations.data} organization={organization} selected={teams} onChange={setTeams} /> : null}
            <RadioCards
              aria-label="How it connects"
              value={method}
              onValueChange={setMethod}
              disabled={paired !== null}
              options={[
                { value: "code", label: "With a pairing code", description: "A computer, Android phone, tablet or TV" },
                { value: "host", label: "Through my computer", description: "An iPhone, iPad, Apple TV, Samsung or LG TV" },
              ]}
            />
            {byCode ? (
              <Input label="Pairing code" required autoComplete="off" autoCapitalize="characters" spellCheck={false} disabled={paired !== null} value={code} onChange={event => setCode(event.target.value)} />
            ) : (
              <>
                <Select
                  label="Computer"
                  required
                  placeholder="Choose a paired computer"
                  description={devices.data && !computers.length ? "Pair a computer first, then come back to add this device." : undefined}
                  disabled={paired !== null || !computers.length}
                  value={host}
                  onValueChange={setHost}
                  options={computers.map(({ device_id, name: label }) => ({ value: device_id, label }))}
                />
                <Select label="Device type" disabled={paired !== null} value={os} onValueChange={setOs} options={HOSTED_OS.map(value => ({ value, label: osName(value) }))} />
                {os === "ios" || os === "ipados" ? null : <Input label="TV network address (optional)" description="Only if your computer cannot find the TV on its own." disabled={paired !== null} value={address} onChange={event => setAddress(event.target.value)} />}
              </>
            )}
            <Input label="Device name" required maxLength={64} disabled={paired !== null} value={name} onChange={event => setName(event.target.value)} />
            <Input label="Pairing lifetime in days" type="number" required min={1} max={30} disabled={paired !== null} value={days} onChange={event => setDays(event.target.value)} />
            <Checkbox label="Show a banner while a Silicon is using this device" description="Applies to the whole device, including its other pairings. You can change it later." checked={banner} onCheckedChange={checked => setBanner(checked === true)} />
            <ResourceError error={action.error} />
            <Button type="submit" disabled={!owner || (!byCode && !host)} loading={action.pending !== null}>{paired ? "Finish device settings" : "Pair device"}</Button>
          </form>
        </Box>
      </Section>
    </Page>
  );
}
