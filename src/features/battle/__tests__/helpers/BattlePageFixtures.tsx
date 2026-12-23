import { ProjectSaveQueue } from "../../../projects/projectSaveQueue";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState, useSyncExternalStore } from "react";
import { vi } from "vitest";
import { renderWithTheme } from "../../../../test/renderWithTheme";
import { EMPTY_AP_RECOVERY_USAGE,type BattleRunStatus } from "../../../../types/battleRunStatus";
import type { GrandClassDefinition,Project } from "../../../../types/project";
import type { Servant } from "../../../../types/servant";
import type { Server } from "../../../../types/server";
import { BattlePage } from "../../BattlePage";


const GRAND_CLASS_DEFINITIONS: GrandClassDefinition[] = [
  {
    id: "saber", label: "剑阶冠位", servantClass: "Saber",
    roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }],
    cardPriorityEnabled: true, autoOrderChangeRoles: ["main"], validationMessage: "戴冠战需要选择 1 到 2 名冠位从者",
  },
  {
    id: "lancer", label: "枪阶冠位", servantClass: "Lancer",
    roles: [{ role: "single", label: "单体", required: true }, { role: "aoe", label: "光炮", required: true }],
    cardPriorityEnabled: false, autoOrderChangeRoles: ["single", "aoe"], validationMessage: "枪阶戴冠战需要分别选择单体和光炮从者",
  },
  {
    id: "caster", label: "术阶冠位", servantClass: "Caster",
    roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }],
    cardPriorityEnabled: false, autoOrderChangeRoles: ["main"], validationMessage: "术阶戴冠战需要选择主冠位，副冠位可选",
  },
  {
    id: "berserker", label: "狂阶冠位", servantClass: "Berserker",
    roles: [{ role: "main", label: "主", required: true }, { role: "deputy", label: "副", required: false }],
    cardPriorityEnabled: true, autoOrderChangeRoles: ["main"], validationMessage: "戴冠战需要选择 1 到 2 名冠位从者",
  },
];


export const SABER: Servant = {
  id: 1,
  variantKey: "1",
  name_cn: "剑阶甲",
  name_jp: "剑阶甲",
  name_en: "Saber A",
  class: "Saber",
  rarity: 5,
};


export const BERSERKER: Servant = {
  id: 2,
  variantKey: "2",
  name_cn: "狂阶乙",
  name_jp: "狂阶乙",
  name_en: "Berserker B",
  class: "Berserker",
  rarity: 5,
};


export const CASTER: Servant = {
  id: 3,
  variantKey: "3",
  name_cn: "术阶丙",
  name_jp: "术阶丙",
  name_en: "Caster C",
  class: "Caster",
  rarity: 5,
};


export const PROJECT: Project = {
  id: "project-1",
  name: "project 1",
  supportServantId: null,
  supportServantVariantKey: null,
  repeatMission: false,
  repeatMode: "single",
  repeatCount: null,
  apRecoveryItems: [],
  slots: [
    { id: "slot-0", type: "servant", servantId: null },
    { id: "slot-1", type: "servant", servantId: null },
    { id: "slot-2", type: "support", servantId: null, craftEssenceId: 1485 },
    { id: "slot-3", type: "servant", servantId: null },
    { id: "slot-4", type: "servant", servantId: null },
    { id: "slot-5", type: "servant", servantId: null },
  ],
};


export function mockProjectCommands() {
  vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
    const typedArgs = args as { project?: Project } | undefined;
    if (cmd === "update_project") {
      return typedArgs?.project ?? null;
    }
    return null;
  });
}


export function renderBattlePage(
  initialProject: Project,
  servants: Servant[] = [SABER, BERSERKER, CASTER],
  battleRunStatus: BattleRunStatus | null = null,
  server: Server = "JP",
  extraProjects: Project[] = [],
) {
  const callbacks = {
    onCreateProject: vi.fn(),
    onRenameProject: vi.fn(),
    onDuplicateProject: vi.fn(),
    onDeleteProject: vi.fn(),
    onCreateProjectGroup: vi.fn(async () => {}),
    onRenameProjectGroup: vi.fn(async () => {}),
    onDeleteProjectGroup: vi.fn(async () => {}),
    onMoveProjectToGroup: vi.fn(async () => {}),
    onReorderProjectGroups: vi.fn(async () => {}),
    onReorderProjectsInGroup: vi.fn(async () => {}),
    onOpenProjectSettings: vi.fn(),
    onBack: vi.fn(),
    onAutomationStart: vi.fn(),
    onLogEntry: vi.fn(),
  };

  let finishRun: (phase?: "stopped" | "finished" | "error") => void;
  function Harness() {
    const [runStatus, setRunStatus] = useState(battleRunStatus);
    useEffect(() => {
      finishRun = (phase = "stopped") => {
        setRunStatus((status) => status && { ...status, phase, endedAtMs: Date.now() });
      };
    }, []);
    const [queue] = useState(() => {
      const queue = new ProjectSaveQueue(project => invoke<Project>("update_project", { project }));
      queue.refresh([initialProject, ...extraProjects]);
      return queue;
    });
    const projects = useSyncExternalStore(queue.subscribe, queue.snapshot);
    const [activeProjectId, setActiveProjectId] = useState<string | null>(initialProject.id);

    return (
      <BattlePage
        server={server}
        projects={projects}
        projectCatalog={{
          schemaVersion: 1,
          groups: [],
          ungroupedProjectIds: projects.map((project) => project.id),
        }}
        grandClassDefinitions={GRAND_CLASS_DEFINITIONS}
        servants={servants}
        activeProjectId={activeProjectId}
        onProjectSelect={setActiveProjectId}
        onCreateProject={callbacks.onCreateProject}
        onRenameProject={callbacks.onRenameProject}
        onDuplicateProject={callbacks.onDuplicateProject}
        onDeleteProject={callbacks.onDeleteProject}
        onCreateProjectGroup={callbacks.onCreateProjectGroup}
        onRenameProjectGroup={callbacks.onRenameProjectGroup}
        onDeleteProjectGroup={callbacks.onDeleteProjectGroup}
        onMoveProjectToGroup={callbacks.onMoveProjectToGroup}
        onReorderProjectGroups={callbacks.onReorderProjectGroups}
        onReorderProjectsInGroup={callbacks.onReorderProjectsInGroup}
        onOpenProjectSettings={callbacks.onOpenProjectSettings}
        onUpdateProject={queue.patch}
        onCommand={queue.command}
        waitForProject={id => queue.wait(id)}
        onBack={callbacks.onBack}
        onAutomationStart={(maxRuns) => {
          callbacks.onAutomationStart(maxRuns);
          setRunStatus({
            phase: "starting",
            startedAtMs: Date.now(),
            endedAtMs: null,
            lastCompletedAtMs: null,
            completedRuns: 0,
            maxRuns,
            apRecoveryUsage: EMPTY_AP_RECOVERY_USAGE,
          });
        }}
        onAutomationStartFailed={() => setRunStatus(status => status && { ...status, phase: "error" })}
        onLogEntry={callbacks.onLogEntry}
        battleRunStatus={runStatus}
      />
    );
  }

  renderWithTheme(<Harness />);
  return { ...callbacks, finishRun: (phase?: "stopped" | "finished" | "error") => finishRun(phase) };
}
