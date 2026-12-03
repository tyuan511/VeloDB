import { Navbar } from "@/components/Navbar";
import { HeroSection } from "@/components/HeroSection";
import { DriversSection } from "@/components/DriversSection";
import { FeaturesSection } from "@/components/FeaturesSection";
import { McpSection } from "@/components/McpSection";
import { DownloadSection } from "@/components/DownloadSection";
import { Footer } from "@/components/Footer";

export default function Home() {
  return (
    <div className="flex min-h-screen flex-col">
      <Navbar />
      <main className="flex-1">
        <HeroSection />
        <DriversSection />
        <FeaturesSection />
        <McpSection />
        <DownloadSection />
      </main>
      <Footer />
    </div>
  );
}
