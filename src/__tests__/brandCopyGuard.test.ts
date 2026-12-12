import { describe, expect, it } from "vitest";

const FRONTEND_SOURCES = import.meta.glob("../**/*.{ts,tsx}", {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

const FRONTEND_ALLOWED_FILES = new Set([
  // Upstream MIT attribution, fork disclosure, and upstream author support dialog
  "src/config/forkAttribution.ts",
  "src/features/status/SupportAuthorDialog.tsx",
  "src/features/settings/SettingsBasicPage.tsx",
  // Legacy placeholder-note stripping compatibility
  "src/features/status/UpdateLogPanel.tsx",
  // FGO Servant Mash Kyrielight (玛修) gameplay identifiers
  "src/features/battle/MashSkillTwoChoice.tsx",
  "src/features/battle/BattleActionSummary.tsx",
  "src/features/battle/SimplePreparationPanel.tsx",
  "src/features/advanced/AdvancedActionSummary.tsx",
  "src/features/projects/BondAutofillDialog.tsx",
  "src/features/projects/BondFormationPreview.tsx",
  "src/devMock/state.ts",
]);

describe("DaVinci Workshop brand copy guard", () => {
  it("contains no leftover user-facing Mash app references in frontend source", () => {
    const violations: string[] = [];

    for (const [globPath, content] of Object.entries(FRONTEND_SOURCES)) {
      const rel = `src/${globPath.replace(/^\.\.\//, "")}`;
      if (rel.includes("/__tests__/") || rel.includes(".test.")) continue;
      if (FRONTEND_ALLOWED_FILES.has(rel)) continue;
      const lines = content.split("\n");
      lines.forEach((line, index) => {
        if (/\bMash\b/.test(line)) {
          violations.push(`${rel}:${index + 1}: ${line.trim()}`);
        }
      });
    }

    expect(violations).toEqual([]);
  });
});
