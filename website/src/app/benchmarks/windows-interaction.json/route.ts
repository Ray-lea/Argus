import interaction from "@/data/windows-interaction.json";

export const dynamic = "force-static";
export const revalidate = false;

// The measurements behind the home page's latency board, exported as a file.
export function GET() {
  return new Response(JSON.stringify(interaction, null, 2) + "\n", {
    headers: { "Content-Type": "application/json; charset=utf-8" },
  });
}
