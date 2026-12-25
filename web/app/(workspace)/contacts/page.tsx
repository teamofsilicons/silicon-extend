import type { Metadata } from "next";
import { Contacts } from "@/components/product/contacts";

export const metadata: Metadata = { title: "Contacts" };

export default function ContactsPage() {
  return <Contacts />;
}
