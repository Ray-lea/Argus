import Replica from "@/components/replica/Replica";
import { DemoLanguageEs } from "@/components/replica/lang/es";
import { Home, homeMetadata } from "@/views/Home";
import "@/styles/home-route.css";

export const metadata = homeMetadata("es");

export default function Page() {
  return (
    <DemoLanguageEs>
      <Home lang="es" demo={<Replica lang="es" />} />
    </DemoLanguageEs>
  );
}
