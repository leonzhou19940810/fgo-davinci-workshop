import copperFruitImage from "../../../src-tauri/resources/images/item_fruit_bronze.png";
import bronzeFruitImage from "../../../src-tauri/resources/images/item_fruit_bronzed_cobalt.png";
import goldFruitImage from "../../../src-tauri/resources/images/item_fruit_golden.png";
import silverFruitImage from "../../../src-tauri/resources/images/item_fruit_silver.png";
import saintQuartzImage from "../../../src-tauri/resources/images/item_saint_quartz.png";
import type { AccountResourceCounts } from "../../types/accountResources";
import type {
  BattleApRecoveryItem,
  BattleApRecoveryLimits
} from "../../types/project";

export const AP_RECOVERY_OPTIONS: {
  value: BattleApRecoveryItem;
  balanceKey: keyof AccountResourceCounts["counts"];
  label: string;
  recoveryLabel: string;
  imageSrc: string;
}[] = [
    {
      value: "gold",
      balanceKey: "gold",
      label: "黄金果实",
      recoveryLabel: "+100% 行动力",
      imageSrc: goldFruitImage,
    },
    {
      value: "silver",
      balanceKey: "silver",
      label: "白银果实",
      recoveryLabel: "+50% 行动力",
      imageSrc: silverFruitImage,
    },
    {
      value: "bronze",
      balanceKey: "blue",
      label: "青铜果实",
      recoveryLabel: "+40 行动力",
      imageSrc: bronzeFruitImage,
    },
    {
      value: "copper",
      balanceKey: "copper",
      label: "赤铜果实",
      recoveryLabel: "+10 行动力",
      imageSrc: copperFruitImage,
    },
    {
      value: "rainbow",
      balanceKey: "saintQuartz",
      label: "圣晶石",
      recoveryLabel: "+100% 行动力",
      imageSrc: saintQuartzImage,
    },
  ];

export const MAX_AP_RECOVERY_LIMIT = 4_294_967_295;

export const EMPTY_AP_RECOVERY_ITEMS: BattleApRecoveryItem[] = [];

export const UNLIMITED_AP_RECOVERY_LIMITS: BattleApRecoveryLimits = {
  rainbow: null,
  gold: null,
  silver: null,
  bronze: null,
  copper: null,
};
