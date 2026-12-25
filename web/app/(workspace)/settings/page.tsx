import type { Metadata } from "next";
import { LoadProblem } from "@/components/foundation/feedback/load-problem";
import { Settings } from "@/components/product/account-pages";
import type { Envelope } from "@/components/product/common";
import type { Account } from "@/lib/product/types";
import { tryApiFetch } from "@/lib/server/rsc";
import { accountsOrigin } from "@/lib/server/site";

export const metadata: Metadata = { title: "Settings" };

export default async function SettingsPage() {
  const me = await tryApiFetch<Envelope<Account>>("/api/v2/me");
  return me.error ? <LoadProblem title="Settings" error={me.error} /> : <Settings me={me.data.data} accountsUrl={accountsOrigin()} />;
}
