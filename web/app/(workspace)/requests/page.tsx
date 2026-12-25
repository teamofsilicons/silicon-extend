import type { Metadata } from "next";
import { Requests } from "@/components/product/account-pages";

export const metadata: Metadata = { title: "Requests" };

export default function RequestsPage() {
  return <Requests />;
}
