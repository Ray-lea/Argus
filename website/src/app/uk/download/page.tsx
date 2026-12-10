import { Download, downloadMetadata } from "@/views/Download";
import "@/styles/pages-route.css";

export const metadata = downloadMetadata("uk");

export default function Page() {
  return <Download lang="uk" />;
}
