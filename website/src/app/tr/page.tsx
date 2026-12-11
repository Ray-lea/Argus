import Replica from "@/components/replica/Replica";
import { DemoLanguageTr } from "@/components/replica/lang/tr";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("tr");

export default function Page() {
  return (
    <DemoLanguageTr>
      <Home lang="tr" demo={<Replica lang="tr" />} />
    </DemoLanguageTr>
  );
}
