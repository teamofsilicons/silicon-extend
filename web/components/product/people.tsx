"use client";

/** Carbons and Silicons as Extend shows them everywhere: photo, name and id, and the field that finds one. */
import { useEffect, useId, useState, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { Avatar } from "@teamofsilicons/silicon-ui/avatar";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { LinkRow, Row } from "@/components/foundation/layout/layout";
import { useAccount } from "@/lib/client/session";
import { ApiError } from "@/lib/errors";
import { call, ResourceError } from "./common";
import styles from "./people.module.css";

export interface Person {
  uuid: string;
  id: string;
  type: "carbon" | "silicon";
  display_name: string;
  pfp_url?: string | null;
  contact_photo_url?: string | null;
  trust: number;
  blocked: boolean;
}

/** The photo saved in the address book first (private, so through this site), then the account's own. */
const photoOf = (person?: Person): string | undefined =>
  person?.contact_photo_url?.startsWith("/api/v2/contacts/photos/") ? `/api${person.contact_photo_url}` : person?.pfp_url || undefined;

const PERSON_ID = /^(c:|si:|[a-f0-9]{8}-)/i;

/** Who an id belongs to. Words that are not an id ("the Carbon who gave access…") are left as they are. */
function usePerson(id: string) {
  const account = useAccount();
  return useQuery({
    queryKey: ["person", account.uuid, id],
    queryFn: ({ signal }) => call<Person>(`/api/v2/people/resolve?id=${encodeURIComponent(id)}`, { signal }),
    enabled: PERSON_ID.test(id),
    staleTime: 60_000,
    retry: false,
  }).data;
}

/** Only the name, inside a sentence. */
export function PersonName({ id, name }: { id: string; name?: string }) {
  return <>{usePerson(id)?.display_name || name || id}</>;
}

function Identity({ name, id }: { name: string; id: string }) {
  return <span className={styles.identity}><span>{name}</span>{name === id ? null : <span className={styles.id}>{id}</span>}</span>;
}

export function PersonCard({ person }: { person: Person }) {
  const name = person.display_name || person.id;
  return <span className={styles.person}><Avatar name={name} src={photoOf(person)} size="sm" aria-hidden="true" /><Identity name={name} id={person.id} /></span>;
}

/** A list row about someone; with `href`, the whole row opens a page. */
export function PersonRow({ id, name, href, detail, note, children }: { id: string; name?: string; href?: string; detail?: ReactNode; note?: ReactNode; children?: ReactNode }) {
  const person = usePerson(id);
  const shown = person?.display_name || name || id;
  const row = { lead: <Avatar name={shown} src={photoOf(person)} size="sm" aria-hidden="true" />, title: <Identity name={shown} id={person?.id ?? id} />, detail };
  return href ? <LinkRow href={href} {...row} /> : <Row note={note} {...row}>{children}</Row>;
}

/** Finds one Carbon or Silicon by name or id. A whole id typed or pasted chooses itself. */
export function PersonPicker({ label, kind, value, onChange }: { label: string; kind?: "carbon" | "silicon"; value: Person | null; onChange: (person: Person | null) => void }) {
  const account = useAccount();
  const [text, setText] = useState("");
  const [term, setTerm] = useState("");
  const [open, setOpen] = useState(false);
  const [index, setIndex] = useState(-1);
  const listId = useId();

  useEffect(() => {
    const timer = setTimeout(() => setTerm(text.trim()), 220);
    return () => clearTimeout(timer);
  }, [text]);

  const typedId = /^(?:c:|si:)\S+$/i.test(term) || /^[\da-f]{8}-[\da-f]{4}-[\da-f]{4}-[\da-f]{4}-[\da-f]{12}$/i.test(term);
  const results = useQuery({
    queryKey: ["people", account.uuid, kind, term],
    queryFn: ({ signal }) => call<{ items: Person[] }>(`/api/v2/people?${new URLSearchParams({ q: term, ...(kind ? { kind } : {}) })}`, { signal }),
    enabled: (open || typedId) && !value,
    staleTime: 15_000,
    retry: false,
  });
  const items = text.trim() === term ? results.data?.items : undefined;
  const exact = items?.find(person => person.id.toLowerCase() === term.toLowerCase() || person.uuid === term);

  useEffect(() => {
    if (!exact || value || !(open || typedId)) return;
    const timer = setTimeout(() => {
      onChange(exact);
      setOpen(false);
      setText("");
    }, 0);
    return () => clearTimeout(timer);
  }, [exact, value, open, typedId, onChange]);

  function choose(person: Person) {
    onChange(person);
    setText("");
    setIndex(-1);
    setOpen(false);
  }

  if (value) {
    return (
      <div className={styles.selection} role="group" aria-label={label}>
        <span className={styles.label} aria-hidden="true">{label}</span>
        <div className={styles.selected}>
          <PersonCard person={value} />
          <Button size="xs" variant="secondary" onClick={() => { onChange(null); setText(""); setOpen(true); }}>Change</Button>
        </div>
      </div>
    );
  }

  return (
    <div className={styles.picker} onBlur={event => { if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false); }}>
      <Input
        label={label}
        placeholder={kind === "silicon" ? "Name or si:id" : "Name, c:id or si:id"}
        role="combobox"
        autoComplete="off"
        aria-expanded={open}
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={open && index >= 0 ? `${listId}-${index}` : undefined}
        value={text}
        onFocus={() => setOpen(true)}
        onChange={event => { setText(event.target.value); setOpen(true); setIndex(-1); }}
        onKeyDown={event => {
          if (event.key === "Escape") { setOpen(false); setIndex(-1); }
          if ((event.key === "ArrowDown" || event.key === "ArrowUp") && items?.length) {
            event.preventDefault();
            setOpen(true);
            setIndex(at => (at < 0 && event.key === "ArrowUp" ? items.length - 1 : (at + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length));
          }
          if (event.key === "Enter") {
            event.preventDefault();
            const chosen = items?.[index] ?? exact;
            if (chosen) choose(chosen);
          }
        }}
      />
      {open ? (
        <div className={styles.options}>
          <div role="listbox" id={listId} aria-label={label}>
            {items?.map((person, at) => (
              <button type="button" role="option" tabIndex={-1} id={`${listId}-${at}`} aria-selected={at === index} key={person.uuid} className={styles.option} onMouseDown={event => event.preventDefault()} onClick={() => choose(person)}>
                <PersonCard person={person} />
                {person.trust > 0 ? <span className={styles.id}>Trust {person.trust}</span> : null}
              </button>
            ))}
          </div>
          <ResourceError error={results.error && ApiError.from(results.error)} />
          {!results.error && !items?.length ? (
            <p className={styles.hint} role="status">{results.isFetching || term !== text.trim() ? "Searching…" : term ? "No matching accounts." : "Enter a name or an id to find someone."}</p>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
