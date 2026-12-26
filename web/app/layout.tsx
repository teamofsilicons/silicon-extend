/**
 * The root layout: <html> and <body>, the look (Silicon UI's stylesheet, then this site's tokens and base, and the Allo
 * face), and the metadata every page shares. It ships no client code: the public pages stay server-rendered HTML with one
 * small island, and the signed-in workspace mounts its providers in app/(workspace)/layout.tsx.
 */
import "@teamofsilicons/silicon-ui/styles.css";
import "@/styles/tokens.css";
import "@/styles/base.css";
import type { Metadata, Viewport } from "next";
import localFont from "next/font/local";
import { connection } from "next/server";
import type { ReactNode } from "react";
import { appConfig } from "@/lib/app.config";
import { publicOrigin } from "@/lib/server/site";

const allo = localFont({ src: "../assets/fonts/allo/allo-latin-v1.woff2", weight: "400 600", display: "swap", variable: "--font-allo" });

export async function generateMetadata(): Promise<Metadata> {
  // Every page is rendered per request, so no address is baked into the build.
  await connection();
  const origin = publicOrigin();
  return {
    metadataBase: new URL(origin),
    title: { default: appConfig.name, template: `%s · ${appConfig.name}` },
    description: appConfig.description,
    applicationName: appConfig.name,
    referrer: "strict-origin-when-cross-origin",
    // The signed-in workspace is private; the landing page opens itself to search engines (app/page.tsx).
    robots: { index: false, follow: false },
    manifest: "/manifest.webmanifest",
    openGraph: { type: "website", siteName: appConfig.name, locale: "en_US", images: [{ url: `${origin}/og.png`, width: 1200, height: 630, alt: `${appConfig.name}: ${appConfig.tagline}` }] },
    twitter: { card: "summary_large_image" },
  };
}

export const viewport: Viewport = {
  width: "device-width",
  initialScale: 1,
  viewportFit: "cover",
  themeColor: "#FCFCFC",
  colorScheme: "light",
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="en" data-theme="light" className={allo.variable}>
      <body>{children}</body>
    </html>
  );
}
