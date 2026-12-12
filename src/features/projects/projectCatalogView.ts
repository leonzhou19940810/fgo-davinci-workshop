import type { Project, ProjectCatalog, ProjectGroup } from "../../types/project";

export const UNGROUPED_KEY = "__ungrouped__";

interface ProjectSection {
  key: string;
  name: string;
  groupId: string | null;
  projects: Project[];
}

export function projectSections(projects: Project[], catalog: ProjectCatalog): ProjectSection[] {
  const byId = new Map(projects.map((project) => [project.id, project]));
  const seen = new Set<string>();
  const sectionForGroup = (group: ProjectGroup): ProjectSection => ({
    key: group.id,
    name: group.name,
    groupId: group.id,
    projects: group.projectIds.flatMap((id) => {
      const project = byId.get(id);
      if (!project || seen.has(id)) return [];
      seen.add(id);
      return [project];
    }),
  });
  const grouped = catalog.groups.map(sectionForGroup);
  const ungroupedProjects = catalog.ungroupedProjectIds.flatMap((id) => {
    const project = byId.get(id);
    if (!project || seen.has(id)) return [];
    seen.add(id);
    return [project];
  });
  for (const project of projects) {
    if (!seen.has(project.id)) ungroupedProjects.push(project);
  }
  return [
    {
      key: UNGROUPED_KEY,
      name: "未分组",
      groupId: null,
      projects: ungroupedProjects,
    },
    ...grouped,
  ];
}

export function projectModeLabel(project: Project) {
  return project.advancedMode ? "戴冠战" : "普通";
}
