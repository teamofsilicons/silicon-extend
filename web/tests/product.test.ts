import assert from "node:assert/strict";
import { test } from "node:test";
import { navFor, navigationType, navItemFor } from "../lib/navigation";
import { canManage, deviceStatus, osName, words } from "../lib/product/devices";

test("a device's status is its most telling fact", () => {
  const ready = { state: "ready", online: true, awake: true } as Parameters<typeof deviceStatus>[0];
  const label = (change: object) => deviceStatus({ ...ready, ...change }).label;
  assert.equal(label({}), "Ready");
  assert.equal(label({ awake: false }), "Asleep");
  assert.equal(label({ online: false, awake: false }), "Offline");
  assert.equal(label({ state: "setup", online: false }), "Finish setup");
  assert.equal(label({ in_use_by_other: true }), "In use");
  assert.equal(label({ removed_at: "2026-12-25T00:00:00Z", in_use_by_other: true }), "Removed");
});

test("codes read as words, and an unknown system still has a name", () => {
  assert.equal(words("session_started"), "Session started");
  assert.equal(osName("macos"), "macOS");
  assert.equal(osName("vision_os"), "Vision os");
});

test("only the owner, or an organization's manager, manages a device", () => {
  const device = (can_manage?: boolean) => ({ owner: { uuid: "u1" }, organization: can_manage === undefined ? undefined : { can_manage } }) as Parameters<typeof canManage>[0];
  assert.equal(canManage(device(), "u1"), true);
  assert.equal(canManage(device(), "u2"), false);
  assert.equal(canManage(device(false), "u1"), false);
  assert.equal(canManage(device(true), "u2"), true);
});

test("addresses belong to one section, and pages move the way the sidebar reads", () => {
  assert.equal(navItemFor("/devices/dev_1")?.href, "/devices");
  assert.equal(navItemFor("/devicesx"), undefined);
  assert.equal(navigationType("/devices", "/settings"), "nav-forward");
  assert.equal(navigationType("/settings", "/devices"), "nav-back");
  assert.equal(navigationType("/devices", "/devices/dev_1"), "nav-fade");
  assert.equal(navFor("silicon").some(item => item.href === "/silicons"), false);
});
