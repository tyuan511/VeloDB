import { cacheLife } from "next/cache";
import {
  FALLBACK_RELEASE,
  GITHUB_REPO,
  type LatestReleaseData,
  type PlatformId,
  type ReleaseAsset,
} from "./velodb";

interface LatestManifestAsset {
  name: string;
  size: number;
  sha256?: string | null;
  url: string;
}

interface LatestManifestPayload {
  version?: string;
  tag?: string;
  releaseUrl?: string;
  publishedAt?: string | null;
  assets?: LatestManifestAsset[];
}

interface GitHubAssetPayload {
  name: string;
  size: number;
  digest?: string | null;
  browser_download_url: string;
}

interface GitHubReleasePayload {
  tag_name?: string;
  html_url?: string;
  published_at?: string | null;
  assets?: GitHubAssetPayload[];
}

interface UnghAssetPayload {
  size: number;
  downloadUrl: string;
}

interface UnghReleasePayload {
  release?: {
    tag?: string;
    publishedAt?: string | null;
    assets?: UnghAssetPayload[];
  };
}

const PLATFORM_SUFFIXES: Record<PlatformId, string> = {
  "macos-arm64": "-macos-arm64.dmg",
  "macos-x86_64": "-macos-x86_64.dmg",
  "windows-x86_64": "-windows-x86_64.zip",
  "linux-x86_64": "-linux-x86_64.tar.gz",
};

const CHINA_MIRROR_PREFIXES = [
  "https://ghfast.top/",
  "https://gh-proxy.com/",
] as const;

// Module-level ETag cache for fallback GitHub API calls (304 responses do not consume rate limit).
let cachedEtag: string | null = null;
let cachedRelease: LatestReleaseData | null = null;

function formatMiB(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "";
  return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
}

function normalizeSha256(digest?: string | null): string | null {
  if (!digest) return null;
  const trimmed = digest.trim();
  if (trimmed.toLowerCase().startsWith("sha256:")) {
    return trimmed.slice("sha256:".length);
  }
  return trimmed || null;
}

async function parseManifestResponse(
  response: Response
): Promise<LatestReleaseData | null> {
  if (!response.ok) {
    return null;
  }

  const payload = (await response.json()) as LatestManifestPayload;
  const tag = payload.tag?.trim();
  const rawAssets = Array.isArray(payload.assets) ? payload.assets : [];

  if (!tag || rawAssets.length === 0) {
    return null;
  }

  const version = payload.version?.trim() || tag.replace(/^v/i, "");
  const releaseUrl =
    payload.releaseUrl || `https://github.com/${GITHUB_REPO}/releases/tag/${tag}`;

  const assets: ReleaseAsset[] = FALLBACK_RELEASE.assets.map((template) => {
    const suffix = PLATFORM_SUFFIXES[template.id];
    const match = rawAssets.find((item) => item.name.endsWith(suffix));
    if (!match) {
      return template;
    }

    return {
      ...template,
      filename: match.name,
      sizeLabel: formatMiB(match.size) || template.sizeLabel,
      sizeBytes: Number.isFinite(match.size) && match.size > 0 ? match.size : template.sizeBytes,
      url: match.url,
      sha256: normalizeSha256(match.sha256),
    };
  });

  return {
    version,
    tag,
    releaseUrl,
    publishedAt: payload.publishedAt ?? null,
    assets,
    source: "github",
  };
}

async function fetchFromLatestManifest(): Promise<LatestReleaseData | null> {
  const manifestUrl = `https://github.com/${GITHUB_REPO}/releases/latest/download/latest.json`;
  const headers = {
    Accept: "application/json",
    "User-Agent": "VeloDB-Website",
  };

  try {
    const response = await fetch(manifestUrl, {
      headers,
      signal: AbortSignal.timeout(3500),
    });
    const parsed = await parseManifestResponse(response);
    if (parsed) {
      return parsed;
    }
    // GitHub responded cleanly (e.g. 404 when latest tag predates latest.json); don't hit mirrors for 404.
    if (response.status === 404) {
      return null;
    }
  } catch {
    // Direct GitHub timed out or failed; try domestic mirrors
  }

  for (const prefix of CHINA_MIRROR_PREFIXES) {
    try {
      const response = await fetch(`${prefix}${manifestUrl}`, {
        headers,
        signal: AbortSignal.timeout(4500),
      });
      const parsed = await parseManifestResponse(response);
      if (parsed) {
        return parsed;
      }
    } catch {
      // Try next mirror
    }
  }

  return null;
}

async function fetchFromGitHubApi(): Promise<LatestReleaseData | null> {
  const headers: Record<string, string> = {
    Accept: "application/vnd.github+json",
    "User-Agent": "VeloDB-Website",
  };

  if (process.env.GITHUB_TOKEN) {
    headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  }
  if (cachedEtag && cachedRelease) {
    headers["If-None-Match"] = cachedEtag;
  }

  const response = await fetch(
    `https://api.github.com/repos/${GITHUB_REPO}/releases/latest`,
    {
      headers,
      signal: AbortSignal.timeout(4500),
    }
  );

  if (response.status === 304 && cachedRelease) {
    return cachedRelease;
  }

  if (!response.ok) {
    return null;
  }

  const payload = (await response.json()) as GitHubReleasePayload;
  const tag = payload.tag_name?.trim();
  const rawAssets = Array.isArray(payload.assets) ? payload.assets : [];

  if (!tag || rawAssets.length === 0) {
    return null;
  }

  const version = tag.replace(/^v/i, "");
  const releaseUrl = payload.html_url || FALLBACK_RELEASE.releaseUrl;

  const assets: ReleaseAsset[] = FALLBACK_RELEASE.assets.map((template) => {
    const suffix = PLATFORM_SUFFIXES[template.id];
    const match = rawAssets.find((item) => item.name.endsWith(suffix));
    if (!match) {
      return template;
    }

    return {
      ...template,
      filename: match.name,
      sizeLabel: formatMiB(match.size) || template.sizeLabel,
      sizeBytes: Number.isFinite(match.size) && match.size > 0 ? match.size : template.sizeBytes,
      url: match.browser_download_url,
      sha256: normalizeSha256(match.digest),
    };
  });

  const result: LatestReleaseData = {
    version,
    tag,
    releaseUrl,
    publishedAt: payload.published_at ?? null,
    assets,
    source: "github",
  };

  const etag = response.headers.get("etag");
  if (etag) {
    cachedEtag = etag;
    cachedRelease = result;
  }

  return result;
}

async function fetchFromUngh(): Promise<LatestReleaseData | null> {
  const response = await fetch(
    `https://ungh.cc/repos/${GITHUB_REPO}/releases/latest`,
    {
      headers: { Accept: "application/json" },
      signal: AbortSignal.timeout(4500),
    }
  );

  if (!response.ok) {
    return null;
  }

  const payload = (await response.json()) as UnghReleasePayload;
  const tag = payload.release?.tag?.trim();
  const rawAssets = Array.isArray(payload.release?.assets)
    ? payload.release.assets
    : [];

  if (!tag || rawAssets.length === 0) {
    return null;
  }

  const version = tag.replace(/^v/i, "");
  const assets: ReleaseAsset[] = FALLBACK_RELEASE.assets.map((template) => {
    const suffix = PLATFORM_SUFFIXES[template.id];
    const match = rawAssets.find((item) => item.downloadUrl.endsWith(suffix));
    if (!match) {
      return template;
    }

    const filename =
      match.downloadUrl.split("/").pop() || `VeloDB-${tag}${suffix}`;
    const fallbackSha =
      tag === FALLBACK_RELEASE.tag ? template.sha256 : null;

    return {
      ...template,
      filename,
      sizeLabel: formatMiB(match.size) || template.sizeLabel,
      sizeBytes: Number.isFinite(match.size) && match.size > 0 ? match.size : template.sizeBytes,
      url: match.downloadUrl,
      sha256: fallbackSha,
    };
  });

  return {
    version,
    tag,
    releaseUrl: `https://github.com/${GITHUB_REPO}/releases/tag/${tag}`,
    publishedAt: payload.release?.publishedAt ?? null,
    assets,
    source: "github",
  };
}

export async function getLatestRelease(): Promise<LatestReleaseData> {
  "use cache";
  cacheLife({
    stale: 60,
    revalidate: 300,
    expire: 3600,
  });

  try {
    const fromManifest = await fetchFromLatestManifest();
    if (fromManifest) {
      return fromManifest;
    }
  } catch {
    // Fall through to GitHub API / ungh for older releases without latest.json
  }

  try {
    const fromGitHub = await fetchFromGitHubApi();
    if (fromGitHub) {
      return fromGitHub;
    }
  } catch {
    // Fall through to ungh CDN proxy
  }

  try {
    const fromUngh = await fetchFromUngh();
    if (fromUngh) {
      return fromUngh;
    }
  } catch {
    // Fall through to static fallback
  }

  return FALLBACK_RELEASE;
}
