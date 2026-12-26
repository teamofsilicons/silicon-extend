/**
 * The signed-in workspace around every page under it: the session is checked here on the server (no session: the
 * hosted sign-in, coming back to this page), then the providers (query client, toasts, the session keeper)
 * and the shell (sidebar, ⌘K, account menu). One instance stays mounted while you move between pages.
 */
import type { ReactNode } from "react";
import { Providers } from "@/components/foundation/providers";
import { Shell } from "@/components/foundation/shell/shell";
import { requireSession } from "@/lib/server/rsc";
import { accountsOrigin, storeUrl } from "@/lib/server/site";

export default async function WorkspaceLayout({ children }: { children: ReactNode }) {
  const session = await requireSession();
  return (
    <Providers session={{ signedIn: true, account: session.account, expiresAt: session.expiresAt }}>
      <Shell account={session.account} accountsUrl={await accountsOrigin()} storeUrl={storeUrl()}>
        {children}
      </Shell>
    </Providers>
  );
}
