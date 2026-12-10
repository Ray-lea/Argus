import Replica from "@/components/replica/Replica";
import { DemoLanguageKo } from "@/components/replica/lang/ko";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("ko");

export default function Page() {
  return (
    <DemoLanguageKo>
      <Home lang="ko" demo={<Replica lang="ko" />} />
    </DemoLanguageKo>
  );
}
