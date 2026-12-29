import type { Metadata } from "next";
import { LoadProblem } from "@/components/foundation/feedback/load-problem";
import type { Envelope } from "@/components/product/common";
import { Devices } from "@/components/product/devices";
import type { Device, Page } from "@/lib/product/types";
import { tryApiFetch } from "@/lib/server/rsc";

export const metadata: Metadata = { title: "Devices" };

export default async function DevicesPage() {
  const devices = await tryApiFetch<Envelope<Page<Device>>>("/api/v2/devices?scope=all&limit=50");
  return devices.error ? <LoadProblem title="Devices" error={devices.error} /> : <Devices initial={devices.data.data} />;
}
