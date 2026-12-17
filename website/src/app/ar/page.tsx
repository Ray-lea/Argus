import Replica from "@/components/replica/Replica";
import { DemoLanguageAr } from "@/components/replica/lang/ar";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("ar");

export default function Page() {
  return (
    <DemoLanguageAr>
      <Home lang="ar" demo={<Replica lang="ar" />} />
    </DemoLanguageAr>
  );
}
