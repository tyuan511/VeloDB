import { Suspense } from "react";
import { Navbar } from "@/components/Navbar";
import { HeroSection } from "@/components/HeroSection";
import { DriversSection } from "@/components/DriversSection";
import { FeaturesSection } from "@/components/FeaturesSection";
import { McpSection } from "@/components/McpSection";
import { DownloadSection } from "@/components/DownloadSection";
import { Footer } from "@/components/Footer";
import { DownloadRouteProvider } from "@/components/DownloadRouteContext";
import { getLatestRelease } from "@/data/releases";
import { FALLBACK_RELEASE, type LatestReleaseData } from "@/data/velodb";

function LandingShell({ release }: { release: LatestReleaseData }) {
  return (
    <div className="flex min-h-screen flex-col">
      <Navbar tag={release.tag} />
      <DownloadRouteProvider>
        <main className="flex-1">
          <HeroSection release={release} />
          <DriversSection />
          <FeaturesSection />
          <McpSection />
          <DownloadSection release={release} />
        </main>
      </DownloadRouteProvider>
      <Footer tag={release.tag} />
    </div>
  );
}

async function DynamicLanding() {
  const release = await getLatestRelease();
  return <LandingShell release={release} />;
}

export default function Home() {
  return (
    <Suspense fallback={<LandingShell release={FALLBACK_RELEASE} />}>
      <DynamicLanding />
    </Suspense>
  );
}
