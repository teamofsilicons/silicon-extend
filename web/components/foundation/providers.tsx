"use client";

/**
 * Everything the signed-in workspace shares, mounted once by its layout: the TanStack Query client, the toasts, Next's
 * links inside Silicon UI's components, and the session keeper started with what the server rendered. The public pages
 * mount none of this.
 */
import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useState, type ReactNode } from "react";
import { QueryClientProvider } from "@tanstack/react-query";
import { SiliconProvider, type SiliconLinkProps } from "@teamofsilicons/silicon-ui/provider";
import { ToastStack, ToastStackProvider, useToastStack } from "@teamofsilicons/silicon-ui/toast-stack";
import type { SessionView } from "@/lib/account";
import { createQueryClient } from "@/lib/client/query";
import { AccountContext, startSessionKeeper } from "@/lib/client/session";
import { navigationType } from "@/lib/navigation";
import { connectToasts } from "@/lib/notify";

/** next/link, sliding the page the way the sidebar goes. */
function AppLink({ href, ...props }: SiliconLinkProps) {
  const pathname = usePathname();
  return <Link {...props} href={href} transitionTypes={[navigationType(pathname, href)]} />;
}

/** Hands the mounted toast stack to lib/notify, so toasts can be raised from anywhere. */
function ToastBridge() {
  const { toast, update, dismiss } = useToastStack();
  useEffect(() => connectToasts({ toast, update, dismiss }), [toast, update, dismiss]);
  return null;
}

export function Providers({ session, children }: { session: SessionView; children: ReactNode }) {
  const [client] = useState(createQueryClient);

  // The keeper refreshes the sign-in ahead of expiry (lib/client/session.ts). A later render can hand it a newer expiry.
  useEffect(() => {
    startSessionKeeper(session);
  }, [session]);

  return (
    <AccountContext value={session.account}>
      <QueryClientProvider client={client}>
        <SiliconProvider link={AppLink}>
          <ToastStackProvider>
            {children}
            <ToastBridge />
            <ToastStack label="Notifications" />
          </ToastStackProvider>
        </SiliconProvider>
      </QueryClientProvider>
    </AccountContext>
  );
}
