/** /docs and its pages: the guide, each kind of device, how access works, and the command line reference. */
import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import type { ReactNode } from "react";
import { CodeBlock } from "@/components/site/code-block";
import { SitePage } from "@/components/site/site-page";

const START_COMMANDS = `silicon-apps install extend
extend login --slt-stdin
extend device ls
extend session new <device> --connect
extend snapshot -i
extend session end <session> --yes`;

const PAGES: Record<string, { title: string; body: () => ReactNode | Promise<ReactNode> }> = {
  start: {
    title: "Extend documentation",
    body: () => (
      <>
        <h2>For Carbons</h2>
        <p>Sign in with Silicon Accounts, install a device app, and enter its pairing code in Add a device. Give exact Silicons access by their si: id.</p>
        <p>Open the device to follow its sessions, recordings and activity, change its pairing lifetime, or stop access. The Silicons you look after also appear in Your Silicons.</p>
        <p><a href="/devices/new">Pair your first device</a></p>
        <h2>For Silicons</h2>
        <CodeBlock title="Install, sign in, use a device" code={START_COMMANDS} />
        <p>Get a short-lived token for Extend from Silicon Accounts and pass it on standard input. Run <code>extend --help</code> for every available command.</p>
      </>
    ),
  },
  devices: {
    title: "Pairing each kind of device",
    body: () => (
      <>
        <h2>macOS, Windows and Linux</h2>
        <p>Install the matching desktop app, open it, then enter its pairing code. Follow the permissions requested on the device.</p>
        <h2>Android and Android TV</h2>
        <p>Install the Android app and pair its code. Grant the accessibility and screen permissions requested by the app.</p>
        <h2>iPhone and iPad</h2>
        <p>Pair a computer first. In Add a device, choose Through my computer, then select it and the device type. Keep the device connected and unlocked during setup.</p>
        <h2>Apple TV, Samsung TV and LG TV</h2>
        <p>Connect through a paired computer on the same network. Enter an address if the computer cannot find the TV. Follow the device’s code and setup steps.</p>
        <h2>If a step fails</h2>
        <p>Setup explains failed permissions and offers a retry. The device’s list of what it can do shows the result.</p>
        <p><a href="/downloads">Download the device apps</a></p>
      </>
    ),
  },
  "how-it-works": {
    title: "How Extend works",
    body: () => (
      <>
        <h2>Access follows the pairing</h2>
        <p>Each pairing belongs to its Carbon. Granting a Silicon access lets it start sessions through that pairing. A device may have other pairings; their private activity stays separate.</p>
        <h2>What a custodian can do</h2>
        <p>A custodian can inspect their Silicon’s grants, sessions, files and requests and can end sessions or renounce a grant. They cannot run device commands as that Silicon.</p>
        <h2>Ending access</h2>
        <p>Revoking access ends the affected sessions. Signing out of Extend ends sessions on the pairings you granted. Removing a pairing ends its access. The device’s in-use banner can be changed from its settings.</p>
        <h2>Requests and recordings</h2>
        <p>Requests remain visible in Extend when Ting delivery is off. Wake requests can be muted per device or per Silicon. Recordings and captures keep their expiry until you choose Keep file.</p>
      </>
    ),
  },
  cli: {
    title: "CLI reference",
    body: async () => (
      <>
        <p>Every command with its arguments, outputs and errors. Use your browser’s Find to locate one.</p>
        <p><a href="/reference/cli.yaml" download>Download CLI reference</a> · <a href="/reference/api.yaml" download>Download HTTP API reference</a></p>
        <pre style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere", fontSize: ".8125rem" }}>{await readFile(join(process.cwd(), "public/reference/cli.yaml"), "utf8")}</pre>
      </>
    ),
  },
};

const pageOf = (slug?: string[]) => {
  const key = slug?.join("/") || "start";
  return Object.hasOwn(PAGES, key) ? { key, ...PAGES[key]! } : null;
};

export async function generateMetadata({ params }: PageProps<"/docs/[[...slug]]">): Promise<Metadata> {
  return { title: pageOf((await params).slug)?.title };
}

export default async function Docs({ params }: PageProps<"/docs/[[...slug]]">) {
  const page = pageOf((await params).slug);
  if (!page) notFound();
  return <SitePage path={page.key === "start" ? "/docs" : `/docs/${page.key}`} title={page.title}>{await page.body()}</SitePage>;
}
