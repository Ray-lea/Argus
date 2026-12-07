import Replica from "@/components/replica/Replica";
import { DemoLanguageJa } from "@/components/replica/lang/ja";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("ja");

export default function Page() {
  return (
    <DemoLanguageJa>
      <Home lang="ja" demo={<Replica lang="ja" />} />
    </DemoLanguageJa>
  );
}
