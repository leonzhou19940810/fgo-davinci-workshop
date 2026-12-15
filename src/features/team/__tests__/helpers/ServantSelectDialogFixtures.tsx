import { Theme } from "@radix-ui/themes";
import { vi } from "vitest";
import { renderWithTheme } from "../../../../test/renderWithTheme";
import type { Servant } from "../../../../types/servant";
import { ServantSelectDialog } from "../../ServantSelectDialog";


export const FIXTURE: Servant[] = [
  {
    id: 284,
    variantKey: "284",
    name_cn: "阿尔托莉雅·卡斯特",
    name_jp: "アルトリア・キャスター",
    name_en: "Altria Caster",
    class: "Caster",
    rarity: 5,
    noblePhantasmName: "真圆集",
  },
  {
    id: 150,
    variantKey: "150",
    name_cn: "梅林",
    name_jp: "マーリン",
    name_en: "Merlin",
    class: "Caster",
    rarity: 5,
    noblePhantasmName: "永久关闭的理想乡",
  },
  {
    id: 215,
    variantKey: "215",
    name_cn: "斯卡哈",
    name_jp: "スカサハ",
    name_en: "Scathach",
    class: "Lancer",
    rarity: 5,
    noblePhantasmName: "贯穿死翔之枪",
  },
];


export function setup(overrides?: {
  servants?: Servant[];
  disabledIds?: number[];
  onSelect?: (s: Servant) => void;
  onSelectAnySupport?: () => Promise<void>;
  onOpenChange?: (open: boolean) => void;
  onPortraitSaved?: () => void;
  appearance?: "light" | "dark";
  bondEquipment?: { key: string; id: number; name: string; borrowed: boolean }[];
  portraitRefreshKey?: number;
  defaultClassFilter?: string;
}) {
  const onSelect = overrides?.onSelect ?? vi.fn();
  const onOpenChange = overrides?.onOpenChange ?? vi.fn();
  const utils = renderWithTheme(
    <ServantSelectDialog
      open={true}
      onOpenChange={onOpenChange}
      onSelect={onSelect}
      onSelectAnySupport={overrides?.onSelectAnySupport}
      servants={overrides?.servants ?? FIXTURE}
      disabledIds={overrides?.disabledIds}
      bondEquipment={overrides?.bondEquipment}
      onPortraitSaved={overrides?.onPortraitSaved}
      portraitRefreshKey={overrides?.portraitRefreshKey}
      defaultClassFilter={overrides?.defaultClassFilter}
    />,
    overrides?.appearance ? { wrapper: ({children}) => <Theme appearance={overrides.appearance}>{children}</Theme> } : undefined
  );
  return { ...utils, onSelect, onOpenChange };
}


export function makeServants(count: number): Servant[] {
  return Array.from({ length: count }, (_, i) => ({
    ...FIXTURE[0],
    id: i + 1,
    variantKey: String(i + 1),
    name_cn: `从者 ${i + 1}`,
  }));
}
