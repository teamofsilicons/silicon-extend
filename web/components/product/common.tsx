"use client";

/** What every product page shares: calls to Extend's API, polled resources and lists, and one action with its outcome. */
import { useState, type ReactNode } from "react";
import { useInfiniteQuery, useQuery, useQueryClient } from "@tanstack/react-query";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { EmptyState } from "@teamofsilicons/silicon-ui/empty-state";
import { HoldToConfirm, type HoldToConfirmProps } from "@teamofsilicons/silicon-ui/hold-to-confirm";
import { OctagonX } from "lucide-react";
import { ErrorAlert } from "@/components/foundation/feedback/error-alert";
import { RowsSkeleton } from "@/components/foundation/feedback/page-skeleton";
import { Box, Rows } from "@/components/foundation/layout/layout";
import { request, type RequestOptions } from "@/lib/client/api";
import { ApiError } from "@/lib/errors";
import { notify } from "@/lib/notify";
import type { Page } from "@/lib/product/types";

export interface Envelope<T> { type: string; data: T }

export async function call<T>(path: string, options: RequestOptions = {}): Promise<T> {
  const reply = await request<Envelope<T> | null>(path, options);
  return reply?.data as T;
}

/** Live pages ask again this often while the tab is in view. */
const POLL_MS = 10_000;

export function useResource<T>(path: string, initialData?: T) {
  return useQuery({ queryKey: [path], queryFn: ({ signal }) => call<T>(path, { signal }), initialData, refetchInterval: POLL_MS });
}

/** A paged list: `items` holds every page loaded so far. Each page is a request, so a longer list asks less often. */
export function useList<T>(path: string, initial?: Page<T>) {
  const { data, error, hasNextPage, isFetchingNextPage, fetchNextPage, refetch } = useInfiniteQuery({
    queryKey: ["list", path],
    queryFn: ({ signal, pageParam }) => call<Page<T>>(pageParam ? `${path}${path.includes("?") ? "&" : "?"}cursor=${encodeURIComponent(pageParam)}` : path, { signal }),
    initialPageParam: "",
    getNextPageParam: last => last.next_cursor || undefined,
    initialData: initial && { pages: [initial], pageParams: [""] },
    refetchInterval: ({ state }) => POLL_MS * (state.data?.pages.length ?? 1),
  });
  return { items: data?.pages.flatMap(page => page.items), error, hasNextPage, isFetchingNextPage, fetchNextPage, refetch };
}

/** People change rarely, so an action does not look every name on the page up again. */
const KEEP = new Set<unknown>(["person", "people", "organizations"]);

/** Runs one action at a time: `pending` names the one running, a failure shows in place, a success is a toast. */
export function useAction() {
  const cache = useQueryClient();
  const [pending, setPending] = useState<string | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  return {
    pending,
    error,
    run: async (done: string, task: () => Promise<unknown>) => {
      setError(null);
      setPending(done);
      try {
        await task();
        await cache.invalidateQueries({ predicate: query => !KEEP.has(query.queryKey[0]) });
        notify.success(done);
      } catch (failure) {
        setError(ApiError.from(failure));
      } finally {
        setPending(null);
      }
    },
  };
}
export type Action = ReturnType<typeof useAction>;

/** Hold for a moment to do something that cannot be undone. Success is a toast and the row changing, so no "Done" here. */
export function Hold({ action, ...props }: Omit<HoldToConfirmProps, "confirmed"> & { action: Action }) {
  return <HoldToConfirm tone="danger" icon={<OctagonX strokeWidth={1.75} />} {...props} confirmed={false} disabled={props.disabled || action.pending !== null} />;
}

export function ResourceError({ error, retry }: { error: ApiError | null; retry?: () => void }) {
  return error ? <ErrorAlert error={error} action={retry ? <Button variant="secondary" size="sm" onClick={retry}>Try again</Button> : undefined} /> : null;
}

export interface EmptyWords { icon?: ReactNode; title: string; description: string; action?: ReactNode }

export function Empty(words: EmptyWords) {
  return <Box><EmptyState {...words} /></Box>;
}

/** A list from loading to its last page: a skeleton, an error with a retry, empty words, or the items and "Load more". */
export function List<T>({ query, empty, wrap = items => <Rows>{items}</Rows>, children }: {
  query: ReturnType<typeof useList<T>>;
  empty: EmptyWords;
  /** What holds the items; a boxed list of rows unless given. */
  wrap?: (items: ReactNode) => ReactNode;
  children: (item: T) => ReactNode;
}) {
  const { items, error, hasNextPage, isFetchingNextPage } = query;
  return (
    <>
      <ResourceError error={error} retry={() => void query.refetch()} />
      {items ? (items.length ? wrap(items.map(children)) : <Empty {...empty} />) : error ? null : <RowsSkeleton />}
      {hasNextPage ? <Button variant="secondary" loading={isFetchingNextPage} onClick={() => void query.fetchNextPage()} style={{ justifySelf: "center" }}>Load more</Button> : null}
    </>
  );
}
