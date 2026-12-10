import Replica from "@/components/replica/Replica";
import { DemoLanguageUk } from "@/components/replica/lang/uk";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("uk");

export default function Page() {
  return (
    <DemoLanguageUk>
      <Home lang="uk" demo={<Replica lang="uk" />} />
    </DemoLanguageUk>
  );
}
