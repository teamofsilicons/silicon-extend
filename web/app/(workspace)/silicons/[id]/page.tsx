import type { Metadata } from "next";
import { SiliconDetail } from "@/components/product/account-pages";

export async function generateMetadata({ params }: PageProps<"/silicons/[id]">): Promise<Metadata> {
  return { title: decodeURIComponent((await params).id) };
}

export default async function SiliconPage({ params }: PageProps<"/silicons/[id]">) {
  return <SiliconDetail id={decodeURIComponent((await params).id)} />;
}
