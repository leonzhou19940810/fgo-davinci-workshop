import { useState } from "react";
import { vi } from "vitest";
import type { Project } from "../../../../types/project";
import { SettingsPage,type SettingsSection } from "../../SettingsPage";



export function SettingsHarness({
  initialSection = "selfCheck",
  onProjectsImported = vi.fn(),
  Page = SettingsPage,
}: {
  initialSection?: SettingsSection;
  onProjectsImported?: (projects: Project[]) => void;
  Page?: typeof SettingsPage;
}) {
  const [section, setSection] = useState<SettingsSection>(initialSection);
  return (
    <Page
      open
      section={section}
      onOpenChange={vi.fn()}
      onSectionChange={setSection}
      onProjectsImported={onProjectsImported}
    />
  );
}
