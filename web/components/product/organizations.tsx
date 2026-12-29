"use client";

/** Sharing a device with the teams of an organization that owns it. */
import { useQuery } from "@tanstack/react-query";
import { Checkbox } from "@teamofsilicons/silicon-ui/checkbox";
import { useAccount } from "@/lib/client/session";
import { ApiError } from "@/lib/errors";
import type { OrganizationContext } from "@/lib/product/types";
import { call } from "./common";
import styles from "./form.module.css";

export function useOrganizations() {
  const account = useAccount();
  const query = useQuery({
    queryKey: ["organizations", account.uuid],
    queryFn: ({ signal }) => call<OrganizationContext>("/api/v2/organizations", { signal }),
    staleTime: 30_000,
    retry: false,
  });
  return { data: query.data, error: query.error && ApiError.from(query.error) };
}

/** The organizations whose devices this account may pair and change. */
export const managed = (context?: OrganizationContext) => context?.organizations.filter(({ capabilities }) => capabilities.admin || capabilities.owner) ?? [];

export function Teams({ context, organization, selected, onChange }: { context: OrganizationContext; organization: string; selected: string[]; onChange: (ids: string[]) => void }) {
  const teams = context.share_targets.filter(target => target.org_id === organization && target.type === "team");
  return (
    <fieldset className={styles.fieldset}>
      <legend>Teams with device access</legend>
      {teams.map(team => {
        const id = team.id.slice(organization.length + 1);
        return <Checkbox key={id} label={team.name} checked={selected.includes(id)} onCheckedChange={checked => onChange(checked === true ? [...selected, id] : selected.filter(other => other !== id))} />;
      })}
      {teams.length ? null : <p className={styles.note}>This organization has no teams.</p>}
    </fieldset>
  );
}
