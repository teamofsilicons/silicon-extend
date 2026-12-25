"use client";

/** Devices: every device the account owns or can use, as cards. */
import Link from "next/link";
import { useDeferredValue, useState } from "react";
import { Monitor, MonitorSmartphone, SearchX, Smartphone, Tablet, Tv } from "lucide-react";
import { Badge } from "@teamofsilicons/silicon-ui/badge";
import { ButtonLink } from "@teamofsilicons/silicon-ui/button-link";
import { Checkbox } from "@teamofsilicons/silicon-ui/checkbox";
import { SearchField } from "@teamofsilicons/silicon-ui/search-field";
import { Page } from "@/components/foundation/layout/layout";
import { useAccount } from "@/lib/client/session";
import { plural } from "@/lib/format";
import { deviceStatus, osName } from "@/lib/product/devices";
import type { Device, DeviceKind, Page as Paged } from "@/lib/product/types";
import { List, useList } from "./common";
import { managed, useOrganizations } from "./organizations";
import { PersonName } from "./people";
import styles from "./devices.module.css";

const ICONS: Record<DeviceKind, typeof Monitor> = { computer: Monitor, phone: Smartphone, tablet: Tablet, tv: Tv };

export function DeviceIcon({ kind }: { kind: DeviceKind }) {
  const Icon = ICONS[kind] ?? MonitorSmartphone;
  return <Icon size={20} strokeWidth={1.75} aria-hidden="true" />;
}

export function StatusBadge({ device }: { device: Device }) {
  const { label, tone } = deviceStatus(device);
  return <Badge tone={tone} size="sm">{label}</Badge>;
}

function DeviceCard({ device }: { device: Device }) {
  const about = [osName(device.os), device.organization?.id, device.days_left === undefined || device.removed_at ? null : `${plural(device.days_left, "day")} left`];
  return (
    <li>
      <Link href={`/devices/${device.device_id}`} className={styles.card} data-kind={device.kind} data-quiet={device.removed_at || !device.online ? "" : undefined}>
        <span className={styles.wash}><span className={styles.icon}><DeviceIcon kind={device.kind} /></span></span>
        <span className={styles.about}>
          <span className={styles.head}><h2 className={styles.name}>{device.name}</h2><StatusBadge device={device} /></span>
          <span className={styles.detail}>{about.filter(Boolean).join(" · ")}</span>
          {device.in_use ? <span className={styles.detail}>In use by <PersonName id={device.in_use.silicon_id} /></span> : null}
        </span>
      </Link>
    </li>
  );
}

export function Devices({ initial }: { initial: Paged<Device> }) {
  const account = useAccount();
  const organizations = useOrganizations();
  const canPair = account.kind === "carbon" || managed(organizations.data).length > 0;
  const [search, setSearch] = useState("");
  const [removed, setRemoved] = useState(false);
  const term = useDeferredValue(search.trim().toLowerCase());
  const query = useList(`/api/v2/devices?scope=all&limit=50${removed ? "&include_removed=true" : ""}`, removed ? undefined : initial);
  const add = canPair ? <ButtonLink as={Link} href="/devices/new" size="sm">Add a device</ButtonLink> : undefined;
  const shown = { ...query, items: query.items?.filter(device => device.name.toLowerCase().includes(term)) };

  return (
    <Page title="Devices" actions={add} width="wide">
      {query.items?.length || removed ? (
        <div className={styles.filters}>
          <SearchField label="Find a device" hideLabel placeholder="Find a device" value={search} onValueChange={setSearch} />
          {account.kind === "carbon" ? <Checkbox label="Show removed devices" checked={removed} onCheckedChange={checked => setRemoved(checked === true)} /> : null}
        </div>
      ) : null}
      <List
        query={shown}
        wrap={cards => <ul role="list" className={styles.grid}>{cards}</ul>}
        empty={term
          ? { icon: <SearchX strokeWidth={1.5} />, title: "No matches", description: query.hasNextPage ? "None of the devices loaded so far has this name. Load more to keep looking." : "No device has this name." }
          : { icon: <MonitorSmartphone strokeWidth={1.5} />, title: "No devices yet", description: canPair ? "Pair a computer, phone or TV, then choose which Silicons can use it." : "Devices shared with you will appear here.", action: add }}
      >
        {device => <DeviceCard key={device.device_id} device={device} />}
      </List>
    </Page>
  );
}
