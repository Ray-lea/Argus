import Replica from "@/components/replica/Replica";
import { DemoLanguageRu } from "@/components/replica/lang/ru";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("ru");

export default function Page() {
  return (
    <DemoLanguageRu>
      <Home lang="ru" demo={<Replica lang="ru" />} />
    </DemoLanguageRu>
  );
}
