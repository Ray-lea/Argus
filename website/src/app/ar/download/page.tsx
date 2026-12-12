import { Download, downloadMetadata } from "@/views/Download";
import "@/styles/pages-route.css";

export const metadata = downloadMetadata("ar");

export default function Page() {
  return <Download lang="ar" />;
}
