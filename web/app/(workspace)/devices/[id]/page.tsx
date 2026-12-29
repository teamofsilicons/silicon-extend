import type { Metadata } from "next";
import { LoadProblem } from "@/components/foundation/feedback/load-problem";
import type { Envelope } from "@/components/product/common";
import { DeviceDetail } from "@/components/product/device-detail";
import type { Device } from "@/lib/product/types";
import { tryApiFetch } from "@/lib/server/rsc";

export const metadata: Metadata = { title: "Device" };

export default async function DevicePage({ params }: PageProps<"/devices/[id]">) {
  const id = decodeURIComponent((await params).id);
  const device = await tryApiFetch<Envelope<Device>>(`/api/v2/devices/${encodeURIComponent(id)}`, { notFound: true });
  return device.error ? <LoadProblem title="Device" error={device.error} /> : <DeviceDetail initial={device.data.data} />;
}
