"use client";

/**
 * The signed-in workspace's frame: Silicon UI's AppShell, as Silicon Accounts sets it up. From 900px a sidebar beside the
 * page box (brand, Search and its ⌘K palette, the sections, the account, other sites); under that a top bar whose menu
 * opens the same sidebar in a sheet. The workspace layout has already checked the session, so this renders signed in.
 */
import Link from "next/link";
import { usePathname, useRouter } from "next/navigation";
import { ViewTransition, useEffect, type ReactNode } from "react";
import { BookOpen, CircleUserRound, LogOut } from "lucide-react";
import { AccountMenu, AccountMenuItem } from "@teamofsilicons/silicon-ui/account-menu";
import { AppShell, useAppShell, type AppShellPlace } from "@teamofsilicons/silicon-ui/app-shell";
import { ButtonLink } from "@teamofsilicons/silicon-ui/button-link";
import type { CommandItem } from "@teamofsilicons/silicon-ui/command-palette";
import { NavItem, NavList } from "@teamofsilicons/silicon-ui/nav-list";
import { BRAND_NAME, Wordmark } from "@/components/foundation/brand/app-mark";
import type { SessionAccount } from "@/lib/account";
import { appConfig } from "@/lib/app.config";
import { useSignOut } from "@/lib/client/session";
import { kindNoun } from "@/lib/format";
import { navigationType, navItemFor, navFor } from "@/lib/navigation";
import { notifyError } from "@/lib/notify";
import styles from "./shell.module.css";

const PAGE_CLASSES = { "nav-forward": "page-forward", "nav-back": "page-back", "nav-fade": "page-fade", default: "page-fade" };

function Sections({ account }: { account: SessionAccount }) {
  const current = navItemFor(usePathname());
  const { closeMenu } = useAppShell();
  return (
    <NavList label={appConfig.name} className={styles.nav} onNavigate={closeMenu}>
      {navFor(account.kind).map(({ href, label, icon: Icon }) => (
        <NavItem key={href} href={href} icon={<Icon strokeWidth={2} aria-hidden="true" />} active={current?.href === href}>{label}</NavItem>
      ))}
    </NavList>
  );
}

function AccountRow({ account, accountsUrl, place, signOut, signingOut }: { account: SessionAccount; accountsUrl: string; place: AppShellPlace; signOut: () => void; signingOut: boolean }) {
  return (
    <AccountMenu name={account.display_name} avatarSrc={account.pfp_url ?? undefined} detail={`${account.id} · ${kindNoun(account.kind)}`} presentation={place === "menu" ? "list" : "menu"} label={`Account menu, ${account.display_name}`}>
      <AccountMenuItem href={accountsUrl} target="_blank" rel="noopener" icon={<CircleUserRound size={16} strokeWidth={2} aria-hidden="true" />}>Your account</AccountMenuItem>
      <AccountMenuItem disabled={signingOut} onClick={signOut} icon={<LogOut size={16} strokeWidth={2} aria-hidden="true" />}>{signingOut ? "Signing out" : "Sign out"}</AccountMenuItem>
    </AccountMenu>
  );
}

export function Shell({ account, accountsUrl, storeUrl, children }: { account: SessionAccount; accountsUrl: string; storeUrl: string; children: ReactNode }) {
  const pathname = usePathname();
  const router = useRouter();
  const { signOut, pending } = useSignOut();
  const leave = () => void signOut().catch(failure => notifyError(failure, "Could not sign out"));

  // The page box scrolls from 900px, not the window, so a new page has to start at its top.
  useEffect(() => {
    document.getElementById("main")?.scrollTo(0, 0);
  }, [pathname]);

  const commands: Array<CommandItem & { run: () => void }> = [
    ...navFor(account.kind).map(({ href, label, icon: Icon, keywords }) => ({ id: href, label, group: "Go to", keywords, icon: <Icon size={16} strokeWidth={2} />, run: () => router.push(href, { transitionTypes: [navigationType(pathname, href)] }) })),
    { id: "docs", label: `${appConfig.name} docs`, description: "Opens in a new tab", group: "Go to", keywords: ["help", "guide"], icon: <BookOpen size={16} strokeWidth={2} />, run: () => void window.open(appConfig.links.docs, "_blank", "noopener") },
    { id: "account", label: "Your account", description: "Silicon Accounts, in a new tab", group: "Account", keywords: ["profile", "photo"], icon: <CircleUserRound size={16} strokeWidth={2} />, run: () => void window.open(accountsUrl, "_blank", "noopener") },
    { id: "sign-out", label: "Sign out", description: `Sign this browser out of ${appConfig.name}`, group: "Account", keywords: ["log out"], icon: <LogOut size={16} strokeWidth={2} />, run: leave },
  ];

  return (
    <AppShell
      brand={<Link href={appConfig.home} className={styles.brand} aria-label={`${BRAND_NAME}, home`}><Wordmark /></Link>}
      nav={<Sections account={account} />}
      account={place => <AccountRow account={account} accountsUrl={accountsUrl} place={place} signOut={leave} signingOut={pending} />}
      links={
        <>
          <ButtonLink href={appConfig.links.docs} target="_blank" rel="noopener" variant="soft" size="xs">Docs</ButtonLink>
          <ButtonLink href={storeUrl} target="_blank" rel="noopener" variant="soft" size="xs">Silicon Apps</ButtonLink>
        </>
      }
      sidebarLabel={`${appConfig.name} sidebar`}
      commands={commands}
      commandsLabel="Search and jump"
      onCommand={item => commands.find(command => command.id === item.id)?.run()}
      storageKey="extend.sidebar-step"
    >
      <ViewTransition key={navItemFor(pathname)?.href ?? pathname} enter={PAGE_CLASSES} exit={PAGE_CLASSES} default="none">
        <div>{children}</div>
      </ViewTransition>
    </AppShell>
  );
}
