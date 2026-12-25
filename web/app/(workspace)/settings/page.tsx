import type { Metadata } from "next";
import { Settings } from "@/components/product/account-pages";
import { accountsOrigin } from "@/lib/server/site";

export const metadata: Metadata = { title: "Settings" };

export default function SettingsPage() {
  return <Settings accountsUrl={accountsOrigin()} />;
}
