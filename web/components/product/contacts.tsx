"use client";

/** The account's Silicon Contacts address book, used in Extend for names, photos and finding people. */
import { useState } from "react";
import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import { BookUser, ContactRound } from "lucide-react";
import { Button } from "@teamofsilicons/silicon-ui/button";
import { Input } from "@teamofsilicons/silicon-ui/input";
import { RowsSkeleton } from "@/components/foundation/feedback/page-skeleton";
import { Box, Page, Row, Rows, Section } from "@/components/foundation/layout/layout";
import { useAccount } from "@/lib/client/session";
import { call, Empty, ResourceError, useAction } from "./common";
import { PersonCard, PersonPicker, type Person } from "./people";
import styles from "./form.module.css";

const PAGE_SIZE = 50;

export function Contacts() {
  const account = useAccount();
  const cache = useQueryClient();
  const action = useAction();
  const [person, setPerson] = useState<Person | null>(null);
  const [name, setName] = useState("");
  const [trust, setTrust] = useState("1");
  const [offset, setOffset] = useState(0);
  const connection = useQuery({
    queryKey: ["contacts-connection", account.uuid],
    queryFn: ({ signal }) => call<{ connected: boolean }>("/api/v2/contacts/connection", { signal }),
  });
  const connected = connection.data?.connected;
  const contacts = useQuery({
    queryKey: ["contacts", account.uuid, offset],
    queryFn: ({ signal }) => call<{ items: Person[]; total: number }>(`/api/v2/contacts?limit=${PAGE_SIZE}&offset=${offset}`, { signal }),
    enabled: connected === true,
    placeholderData: keepPreviousData,
  });

  function select(next: Person | null) {
    setPerson(next);
    setName(next?.display_name || next?.id || "");
    setTrust(String(next?.trust || 1));
  }
  async function connect(enabled: boolean) {
    await call("/api/v2/contacts/connection", { method: "PUT", body: { type: "contacts_connection", data: { enabled } } });
    cache.setQueryData(["contacts-connection", account.uuid], { connected: enabled });
    // Names and photos come from the address book, so every one of them is looked up again.
    await Promise.all(["person", "people", "contacts"].map(key => cache.resetQueries({ queryKey: [key, account.uuid] })));
    select(null);
    setOffset(0);
  }
  async function save() {
    if (!person) return;
    await call("/api/v2/contacts", { method: "POST", body: { type: "contact", data: { id: person.uuid, name, trust: Number(trust) } } });
    await Promise.all(["person", "people"].map(key => cache.invalidateQueries({ queryKey: [key, account.uuid] })));
    select(null);
  }

  const total = contacts.data?.total ?? 0;
  return (
    <Page title="Contacts" actions={connected ? <Button variant="secondary" size="sm" loading={action.pending === "Contacts disconnected"} disabled={action.pending !== null} onClick={() => void action.run("Contacts disconnected", () => connect(false))}>Disconnect</Button> : undefined}>
      <ResourceError error={connection.error} retry={() => void connection.refetch()} />
      <ResourceError error={action.error} />
      {connection.isPending ? <RowsSkeleton /> : null}
      {connected === false ? (
        <Empty
          icon={<BookUser strokeWidth={1.5} />}
          title="Use your address book here"
          description="See the names and photos you saved, find Carbons and Silicons you trust, and save new ones."
          action={<Button loading={action.pending !== null} onClick={() => void action.run("Contacts connected", () => connect(true))}>Connect Silicon Contacts</Button>}
        />
      ) : null}
      {connected ? (
        <>
          <Section title={person?.trust ? "Edit contact" : "Add a contact"}>
            <Box>
              <form className={styles.form} onSubmit={event => { event.preventDefault(); void action.run("Contact saved", save); }}>
                <PersonPicker label="Carbon or Silicon" value={person} onChange={select} />
                {person ? (
                  <>
                    <Input required label="Saved name" maxLength={200} value={name} onChange={event => setName(event.target.value)} />
                    <Input required label="Trust" type="number" min={1} max={255} description="1 is saved. 2 is trusted. Higher values appear first." value={trust} onChange={event => setTrust(event.target.value)} />
                  </>
                ) : null}
                <Button type="submit" disabled={!person} loading={action.pending === "Contact saved"}>Save contact</Button>
              </form>
            </Box>
          </Section>
          <Section title="Saved contacts">
            <ResourceError error={contacts.error} retry={() => void contacts.refetch()} />
            {contacts.data?.items.length ? (
              <Rows>
                {contacts.data.items.map(contact => (
                  <Row key={contact.uuid} title={<PersonCard person={contact} />}>
                    <span className={styles.note}>Trust {contact.trust}{contact.blocked ? " · Blocked" : ""}</span>
                    <Button variant="ghost" size="sm" aria-label={`Edit ${contact.display_name || contact.id}`} onClick={() => { select(contact); document.getElementById("main")?.scrollTo(0, 0); }}>Edit</Button>
                  </Row>
                ))}
              </Rows>
            ) : contacts.data ? (
              <Empty icon={<ContactRound strokeWidth={1.5} />} title="No contacts yet" description="Save a Carbon or Silicon above and it is listed here." />
            ) : contacts.error ? null : <RowsSkeleton />}
            {total > PAGE_SIZE ? (
              <div className={styles.actions}>
                <Button variant="secondary" size="sm" disabled={offset === 0} onClick={() => setOffset(offset - PAGE_SIZE)}>Previous</Button>
                <Button variant="secondary" size="sm" disabled={offset + PAGE_SIZE >= total} onClick={() => setOffset(offset + PAGE_SIZE)}>Next</Button>
                <span className={styles.note}>{offset + 1} to {Math.min(offset + PAGE_SIZE, total)} of {total}</span>
              </div>
            ) : null}
          </Section>
        </>
      ) : null}
    </Page>
  );
}
