import Replica from "@/components/replica/Replica";
import { DemoLanguageEn } from "@/components/replica/lang/en";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("en");

export default function Page() {
  return (
    <DemoLanguageEn>
      <Home lang="en" demo={<Replica lang="en" />} />
    </DemoLanguageEn>
  );
}
