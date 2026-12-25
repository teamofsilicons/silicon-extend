import type { Metadata } from "next";
import { Silicons } from "@/components/product/account-pages";

export const metadata: Metadata = { title: "Your Silicons" };

export default function SiliconsPage() {
  return <Silicons />;
}
