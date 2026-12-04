import type { MetadataRoute } from "next";

export default function sitemap(): MetadataRoute.Sitemap {
  return [
    {
      url: "https://velodb.fastvibe.dev",
      changeFrequency: "weekly",
      priority: 1,
    },
  ];
}
