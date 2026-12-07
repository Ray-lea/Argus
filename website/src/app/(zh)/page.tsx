import Replica from "@/components/replica/Replica";
import { DemoLanguageZh } from "@/components/replica/lang/zh";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("zh");

export default function Page() {
  return (
    <DemoLanguageZh>
      <Home lang="zh" demo={<Replica />} />
    </DemoLanguageZh>
  );
}
