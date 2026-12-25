import type { Device } from "./types";

const OS: Record<string, string> = {
  macos: "macOS", windows: "Windows", linux: "Linux", android: "Android", android_tv: "Android TV",
  ios: "iPhone", ipados: "iPad", tvos: "Apple TV", samsung_tv: "Samsung TV", lg_tv: "LG TV",
};
export const osName = (os: string): string => OS[os] ?? words(os);

/** The devices that connect through a paired computer. */
export const HOSTED_OS = ["ios", "ipados", "tvos", "samsung_tv", "lg_tv"];

/** The service's codes as words: "session_started" is "Session started", "screen.read" is "Screen read". */
export const words = (value: string): string => (value.charAt(0).toUpperCase() + value.slice(1)).replace(/[._]/g, " ");

export interface DeviceStatus { label: string; tone: "neutral" | "info" | "success" | "warning" }

/** What a device is doing, the most telling fact first. */
export function deviceStatus(device: Pick<Device, "removed_at" | "in_use" | "in_use_by_other" | "state" | "online" | "awake">): DeviceStatus {
  if (device.removed_at) return { label: "Removed", tone: "neutral" };
  if (device.in_use || device.in_use_by_other) return { label: "In use", tone: "info" };
  if (device.state === "setup") return { label: "Finish setup", tone: "warning" };
  if (!device.online) return { label: "Offline", tone: "neutral" };
  if (device.awake === false) return { label: "Asleep", tone: "neutral" };
  return { label: "Ready", tone: "success" };
}

/** Whether the account may change the device, not only use it. */
export const canManage = (device: Pick<Device, "organization" | "owner">, accountUuid: string): boolean =>
  device.organization ? device.organization.can_manage : device.owner.uuid === accountUuid;
