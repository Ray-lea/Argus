import Replica from "@/components/replica/Replica";
import { DemoLanguageFr } from "@/components/replica/lang/fr";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("fr");

export default function Page() {
  return (
    <DemoLanguageFr>
      <Home lang="fr" demo={<Replica lang="fr" />} />
    </DemoLanguageFr>
  );
}
