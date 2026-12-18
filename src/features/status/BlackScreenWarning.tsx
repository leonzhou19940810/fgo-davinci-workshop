import { Text } from "@radix-ui/themes";

export function BlackScreenWarning({ singleFrame = false }: { singleFrame?: boolean }) {
  return <Text as="p" size="2" color="amber" role="status" mb="2">
    {singleFrame
      ? "这张截图为纯黑，可能是设备息屏或游戏尚未启动。请先唤醒设备并打开 FGO，若持续黑屏可按以下步骤排查。"
      : "检测到模拟器游戏画面为纯黑屏："}MuMu 请在设置中切换显卡渲染模式（优先 DirectX/兼容模式、关闭 Vulkan）并在右下角「选择模拟器」指定安装目录，开了后台保活请先启动 FGO 再重连；雷电请切换显卡渲染模式/关闭高帧率后重启模拟器并确认 1920×1080 横屏。
  </Text>;
}
