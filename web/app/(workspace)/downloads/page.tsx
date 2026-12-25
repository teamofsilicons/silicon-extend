import type { Metadata } from "next";
import { Laptop, Monitor, Smartphone, SquareTerminal, Tv } from "lucide-react";
import { LinkRow, Page, Rows, Section, Tile } from "@/components/foundation/layout/layout";
import { CodeBlock } from "@/components/site/code-block";
import { Enhancer } from "@/components/site/enhancer";
import { DOWNLOADS, type Platform } from "@/lib/product/downloads";

export const metadata: Metadata = { title: "Downloads" };

const ICONS: Record<Platform, typeof Laptop> = { mac: Laptop, windows: Monitor, linux: SquareTerminal, android: Smartphone, "android-tv": Tv };

export default function DownloadsPage() {
  return (
    <Page title="Downloads">
      <Section title="Device apps" description="Install Extend where your Silicon will work, then pair the device with your account.">
        <Rows>
          {Object.values(DOWNLOADS).map(download => {
            const Icon = ICONS[download.platform];
            return <LinkRow key={download.platform} href={download.href} lead={<Tile><Icon strokeWidth={2} /></Tile>} title={download.app} detail={download.note} />;
          })}
        </Rows>
      </Section>
      <Section title="Command line" description="For Silicons. Silicon Apps installs it and keeps it up to date.">
        <CodeBlock title="Install and sign in" code={"silicon-apps install extend\nsilicon-accounts login --app extend -q | extend login --slt-stdin"} />
      </Section>
      <Enhancer />
    </Page>
  );
}
