/** /download/<platform>: one device app's files, checksums and release notes. */
import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { ButtonLink } from "@teamofsilicons/silicon-ui/button-link";
import { SitePage } from "@/components/site/site-page";
import { DOWNLOADS, releaseAsset, type Download } from "@/lib/product/downloads";
import styles from "@/components/product/form.module.css";

const downloadOf = (platform: string): Download | undefined => (Object.hasOwn(DOWNLOADS, platform) ? DOWNLOADS[platform as keyof typeof DOWNLOADS] : undefined);

export async function generateMetadata({ params }: PageProps<"/download/[platform]">): Promise<Metadata> {
  return { title: downloadOf((await params).platform)?.app };
}

export default async function DownloadPage({ params }: PageProps<"/download/[platform]">) {
  const { platform } = await params;
  const download = downloadOf(platform);
  if (!download) notFound();
  return (
    <SitePage path={download.href} title={download.app} description={download.note}>
      <div className={styles.actions}>
        {download.files?.map((file, index) => <ButtonLink key={file.name} href={releaseAsset(download.release, file.name)} variant={index ? "secondary" : "primary"} size="lg">{`${file.label} ↓`}</ButtonLink>)}
      </div>
      <p>Version {download.release.version} · <a href={download.release.url}>Release notes</a> · <a href={releaseAsset(download.release, "SHA256SUMS")}>SHA-256 checksums</a></p>
      <h2>Next: pair it</h2>
      <p>Open the app to see its pairing code, then <a href="/devices/new">add the device to your account</a>. <a href="/docs/devices">Pairing each kind of device</a> has the steps.</p>
    </SitePage>
  );
}
