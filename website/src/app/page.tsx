import { Suspense } from "react";
import { Navbar } from "@/components/Navbar";
import { HeroSection } from "@/components/HeroSection";
import { ShowcaseSection } from "@/components/ShowcaseSection";
import { DriversSection } from "@/components/DriversSection";
import { FeaturesSection } from "@/components/FeaturesSection";
import { PerformanceSection } from "@/components/PerformanceSection";
import { McpSection } from "@/components/McpSection";
import { DownloadSection } from "@/components/DownloadSection";
import { Footer } from "@/components/Footer";
import { DownloadRouteProvider } from "@/components/DownloadRouteContext";
import { BandwidthProvider } from "@/components/BandwidthContext";
import { CommandPalette } from "@/components/CommandPalette";
import { MotionProvider } from "@/components/motion/MotionProvider";
import { LocaleProvider } from "@/i18n/LocaleContext";
import { getLatestRelease } from "@/data/releases";
import { FALLBACK_RELEASE, type LatestReleaseData } from "@/data/velodb";

function LandingShell({ release }: { release: LatestReleaseData }) {
  return (
    <LocaleProvider>
      <div className="flex min-h-screen flex-col">
        <Navbar tag={release.tag} />
        <BandwidthProvider>
          <DownloadRouteProvider>
            <main className="flex-1">
              <HeroSection release={release} />
              <ShowcaseSection />
              <DriversSection />
              <FeaturesSection />
              <PerformanceSection release={release} />
              <McpSection />
              <DownloadSection release={release} />
            </main>
            <CommandPalette release={release} />
          </DownloadRouteProvider>
        </BandwidthProvider>
        <Footer tag={release.tag} />
      </div>
    </LocaleProvider>
  );
}

async function DynamicLanding() {
  const release = await getLatestRelease();
  return <LandingShell release={release} />;
}

export default function Home() {
  return (
    <MotionProvider>
      <Suspense fallback={<LandingShell release={FALLBACK_RELEASE} />}>
        <DynamicLanding />
      </Suspense>
    </MotionProvider>
  );
}
