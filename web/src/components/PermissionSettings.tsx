import { approvalPopup, awaitApproval } from "../lib/approval-popup";
import { randomState } from "../lib/auth";
import { createEffect, createSignal, For, on, onCleanup, Show } from "solid-js";
import { toApiError, type ApiError, type FeaturePermission, type FeaturePermissionRequest } from "../lib/api";
import { session } from "../lib/session";
import { Button, ErrorNote, Spinner } from "./ui";

const FEATURES = [
  { id: "store", name: "Store files in Briefcase", audience: "briefcase", endpoints: ["briefcase.uploads.reserve", "briefcase.uploads.commit", "briefcase.uploads.status"] },
  { id: "read", name: "Read files from Briefcase", audience: "briefcase", endpoints: ["briefcase.files.read"] },
  { id: "share", name: "Share Briefcase files", audience: "briefcase", endpoints: ["briefcase.invitations.create"] },
  { id: "trash", name: "Move Briefcase files to trash", audience: "briefcase", endpoints: ["briefcase.entries.trash"] },
  { id: "notify", name: "Send and receive Ting notifications", audience: "ting", endpoints: ["tings.send", "subscriptions.register"] },
];
const ACTION_NAMES: Record<string, string> = {
  "briefcase.uploads.reserve": "Prepare file uploads",
  "briefcase.uploads.commit": "Save uploaded files",
  "briefcase.uploads.status": "Check upload progress",
  "briefcase.files.read": "Read files",
  "briefcase.invitations.create": "Share files",
  "briefcase.entries.trash": "Move files to trash",
  "tings.send": "Send notifications",
  "subscriptions.register": "Receive notifications",
};

/** Approval stays with the selected account, team and environment; actions are retried separately. */
export function PermissionSettings() {
  const s = session();
  const [rows, setRows] = createSignal<FeaturePermission[] | null>(null);
  const [selected, setSelected] = createSignal("store");
  const [pending, setPending] = createSignal<FeaturePermissionRequest | null>(null);
  const [code, setCode] = createSignal("");
  const [saveInterrupted, setSaveInterrupted] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<ApiError | null>(null);
  const [message, setMessage] = createSignal("");
  let generation = 0;
  let startKey: string | null = null;
  let popupState: string | null = null;
  let popupAbort: AbortController | null = null;
  let completion: { code: string; key: string } | null = null;

  async function load(current: number) {
    try {
      const result = await s.client().permissions();
      if (current === generation) setRows(result);
    } catch (e) {
      if (current === generation) setError(toApiError(e));
    }
  }
  createEffect(on([() => s.member()?.type, () => s.member()?.id, s.team, s.world], () => {
    const current = ++generation;
    setPending(null); setCode(""); setSaveInterrupted(false); setRows(null); setError(null); setMessage(""); setBusy(false);
    startKey = null; popupState = null; popupAbort?.abort(); popupAbort = null; completion = null;
    if (s.member() && s.team()) void load(current);
  }));
  onCleanup(() => { generation++; popupAbort?.abort(); completion = null; });

  async function start() {
    const current = generation;
    const feature = FEATURES.find((f) => f.id === selected())!;
    let popup: Window | undefined;
    startKey ??= crypto.randomUUID(); popupState ??= randomState();
    setBusy(true); setError(null); setMessage("");
    try {
      popup = approvalPopup(); popupAbort = new AbortController();
      const client = s.client();
      const request = await client.requestPermissions(feature.endpoints.map((endpoint_id) => ({ audience: feature.audience, endpoint_id })), startKey, { redirect_uri: new URL("/auth/obo/callback", location.origin).href, state: popupState });
      if (current !== generation) { popup.close(); return; }
      if (request.state !== popupState) throw new Error("This approval did not match its original request. Start again.");
      setPending(request); setCode(""); setSaveInterrupted(false); completion = null;
      await awaitApproval(popup, request.consent_url, request.state, async value => {
        if (current !== generation || client !== s.client()) throw new Error("Account or organization changed. Start a new approval.");
        await saveApproval(request, value, current);
      }, popupAbort.signal);
    } catch (e) {
      popup?.close(); if (current === generation) setError(toApiError(e));
    } finally {
      if (current === generation) { setBusy(false); popupAbort = null; }
    }
  }

  async function saveApproval(request: FeaturePermissionRequest, value: string, current: number) {
    if (current !== generation) throw new Error("Account or organization changed. Start a new approval.");
    if (completion?.code !== value) completion = { code: value, key: crypto.randomUUID() };
    setCode(value); setSaveInterrupted(false);
    try {
      const result = await s.client().completePermissions(request.id, value, completion.key, request.state);
      if (current !== generation) throw new Error("Account or organization changed. Start a new approval.");
      setRows(result); setPending(null); setCode(""); startKey = null; popupState = null; completion = null;
      setMessage("Access approved. Return to the feature and retry your action. You can revoke this access in IAM at any time.");
    } catch (error) {
      if (current === generation) setSaveInterrupted(true);
      throw error;
    }
  }

  async function reviewPending() {
    const request = pending(); if (!request) return;
    const current = generation;
    let popup: Window | undefined;
    setBusy(true); setError(null);
    try {
      popup = approvalPopup(); popupAbort?.abort(); popupAbort = new AbortController();
      if (!request.state) throw new Error("Start a new approval to open the IAM popup.");
      await awaitApproval(popup, request.consent_url, request.state, value => saveApproval(request, value, current), popupAbort.signal);
    } catch (error) { popup?.close(); if (current === generation) setError(toApiError(error)); }
    finally { if (current === generation) { setBusy(false); popupAbort = null; } }
  }

  async function complete(event: Event) {
    event.preventDefault();
    const request = pending(); const value = code().trim();
    if (!request || !value || value.length > 16384) return;
    const current = generation;
    setBusy(true); setError(null);
    try { await saveApproval(request, value, current); }
    catch (error) { if (current === generation) setError(toApiError(error)); }
    finally { if (current === generation) setBusy(false); }
  }

  return (
    <div class="card" id="feature-permissions" data-testid="settings-permissions">
      <h2 class="card-title">Feature access.</h2>
      <p class="fine">Choose what Extend can do for <strong>{s.member()?.id}</strong> in <strong>{s.team()}</strong>. Review each request in IAM, including the account and organization used by each app.</p>
      <Show when={rows()} fallback={<Show when={!error() && s.team()}><Spinner inline label="Loading approved access…" /></Show>}>
        {(items) => <Show when={items().length} fallback={<p class="muted">No feature access approved for this account and organization yet.</p>}>
          <ul><For each={items()}>{(item) => <li><strong>{item.audience === "briefcase" ? "Briefcase" : item.audience === "ting" ? "Ting" : item.audience}</strong> · {ACTION_NAMES[item.endpoint_id] ?? item.endpoint_id}<br /><span class="fine">{item.actor.public_id ?? item.actor.id ?? "Approved account"} · {item.org_id}</span></li>}</For></ul>
        </Show>}
      </Show>
      <Show when={message()}><p role="status">{message()}</p></Show>
      <Show when={!pending()} fallback={
        <form onSubmit={complete} class="testing-form">
          <Show when={!saveInterrupted()}><p><Button onClick={reviewPending} disabled={busy()}>Review access in IAM</Button></p></Show>
          <Show when={saveInterrupted()}><p role="status">Approval received. Saving it was interrupted; retry without approving again.</p></Show>
          <p class="fine">Review access in the IAM popup. If you have a manual approval code, you can enter it below. Approval does not run the original action.</p>
          <label for="feature-code">IAM approval code</label>
          <div class="input-row">
            <input id="feature-code" type="password" autocomplete="off" spellcheck={false} maxlength={16384} value={code()} onInput={(e) => setCode(e.currentTarget.value)} required />
            <Button type="submit" busy={busy()} disabled={!code().trim()}>{saveInterrupted() ? "Retry saving approval" : "Save approval"}</Button>
          </div>
          <Button variant="ghost" disabled={busy()} onClick={() => { popupAbort?.abort(); popupAbort = null; setPending(null); setCode(""); setSaveInterrupted(false); setError(null); completion = null; startKey = null; popupState = null; }}>Cancel</Button>
        </form>
      }>
        <label for="feature-choice">Feature</label>
        <div class="input-row">
          <select id="feature-choice" value={selected()} disabled={busy()} onChange={(e) => { setSelected(e.currentTarget.value); startKey = null; setError(null); }}>
            <For each={FEATURES}>{(feature) => <option value={feature.id}>{feature.name}</option>}</For>
          </select>
          <Button onClick={start} busy={busy()} disabled={!s.team()}>Request access</Button>
        </div>
      </Show>
      <Show when={selected() === "notify"}><p class="fine">For notifications, choose this account and the device organization in IAM. Then turn on notifications below.</p></Show>
      <ErrorNote error={error()} compact />
    </div>
  );
}
