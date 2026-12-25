"use client";

/** A workspace page whose first request failed: the page's own title, and the service's words in place of its content. */
import { useTransition } from "react";
import { useRouter } from "next/navigation";
import { Button } from "@teamofsilicons/silicon-ui/button";
import type { ApiErrorInit } from "@/lib/errors";
import { Page } from "@/components/foundation/layout/layout";
import { ErrorAlert } from "./error-alert";

export function LoadProblem({ title, error }: { title: string; error: ApiErrorInit }) {
  const router = useRouter();
  const [pending, retry] = useTransition();
  return (
    <Page title={title}>
      <ErrorAlert error={error} title={`${title} could not be loaded`} action={<Button size="sm" variant="secondary" disabled={pending} onClick={() => retry(() => router.refresh())}>Try again</Button>} />
    </Page>
  );
}
