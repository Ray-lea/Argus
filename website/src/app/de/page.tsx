import Replica from "@/components/replica/Replica";
import { DemoLanguageDe } from "@/components/replica/lang/de";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("de");

export default function Page() {
  return (
    <DemoLanguageDe>
      <Home lang="de" demo={<Replica lang="de" />} />
    </DemoLanguageDe>
  );
}
