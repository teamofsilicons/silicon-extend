/**
 * GET /og.png: the app's Open Graph image (1200 by 630), as the landing page opens: the mark and name, and the two-tone
 * headline over a strip of its picture's sky. Drawn once at build time from lib/app.config.ts.
 */
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { ImageResponse } from "next/og";
import { appConfig } from "@/lib/app.config";
import { markSvg, svgDataUri } from "@/lib/brand-svg";

export const dynamic = "force-static";

const font = readFile(join(process.cwd(), "assets", "fonts", "allo", "allo-og.ttf"));
const name = appConfig.brandPrefix ? `${appConfig.brandPrefix} ${appConfig.name}` : appConfig.name;

export async function GET() {
  const [first, second] = appConfig.landing.headline.split("\n");
  return new ImageResponse(
    (
      <div style={{ width: "100%", height: "100%", display: "flex", flexDirection: "column", justifyContent: "space-between", backgroundColor: "#FFFFFF", color: "#1B1B1B", fontFamily: "Allo" }}>
        <div style={{ display: "flex", alignItems: "center", gap: 18, padding: "72px 84px 0", fontSize: 34 }}>
          {/* eslint-disable-next-line @next/next/no-img-element -- next/og draws plain elements */}
          <img src={svgDataUri(markSvg())} width={56} height={56} alt="" style={{ borderRadius: 12 }} />
          <span>{name}</span>
        </div>
        <div style={{ display: "flex", flexDirection: "column", padding: "0 84px", fontSize: 104, lineHeight: 1.06, letterSpacing: -3 }}>
          <span>{first}</span>
          <span style={{ color: "#335CF0" }}>{second}</span>
        </div>
        <div style={{ display: "flex", height: 96, backgroundImage: "linear-gradient(100deg, #4C86FF, #8FB4FF 40%, #FFC9A8 70%, #EF8B56)" }} />
      </div>
    ),
    { width: 1200, height: 630, fonts: [{ name: "Allo", data: await font, weight: 600, style: "normal" }], headers: { "Cache-Control": "public, max-age=3600, stale-while-revalidate=86400" } },
  );
}
