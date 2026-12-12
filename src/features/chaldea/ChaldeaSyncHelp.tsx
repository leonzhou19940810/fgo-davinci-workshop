import { useState } from "react";
import { Button, Text } from "@radix-ui/themes";
import { ChevronDownIcon, ExternalLinkIcon, QuestionMarkCircledIcon } from "@radix-ui/react-icons";
import { openExternalUrl } from "../../tauri";

const reqableDownload = "https://reqable.com/zh-CN/download/";

export function ChaldeaSyncHelp() {
  const [linkError, setLinkError] = useState(false);
  function download() {
    setLinkError(false);
    void openExternalUrl(reqableDownload).catch(() => setLinkError(true));
  }
  return <details className="chaldea-help">
    <summary><QuestionMarkCircledIcon /><span>使用说明</span><Text size="1" color="gray">首次配置 · 同步顺序 · 常见问题</Text><ChevronDownIcon className="chaldea-help-chevron" /></summary>
    <div className="chaldea-help-content" role="region" aria-label="迦勒底同步使用说明">
      <section>
        <Text as="div" size="2" weight="medium">首次使用</Text>
        <ol className="chaldea-help-steps">
          <li><strong>连接模拟器。</strong>开启 Android 模拟器的 ADB 调试，在达·芬奇工房中连接设备，再在本页上方选择正确区服的 FGO 客户端。</li>
          <li><strong>安装 Reqable。</strong>在模拟器中安装对应的 Android 版，首次打开请自行阅读并接受协议，再选独立模式（Standalone）。
            <Button size="1" variant="ghost" onClick={download}>Reqable 官方下载 <ExternalLinkIcon /></Button>
            {linkError && <Text as="p" size="1" color="red" role="alert">未能打开下载页，请重试或访问 reqable.com。</Text>}
          </li>
          <li><strong>确认首次配置。</strong>点击「同步迦勒底」，按提示「确认配置并继续」，达·芬奇工房会自动配置证书与同步连接。Android 首次弹出 VPN 授权时，选择允许。</li>
        </ol>
        <Text as="p" size="1" color="gray">证书配置需要模拟器已有 Root 权限；达·芬奇工房不会自动解锁 Root。是否兼容以环境检测结果为准。</Text>
      </section>
      <section>
        <Text as="div" size="2" weight="medium">每次同步</Text>
        <p className="chaldea-help-order"><strong>先等达·芬奇工房显示「等待登录」，再由你正常返回游戏标题并登录。</strong></p>
        <p>「同步迦勒底」优先读取本地记录；要更新资料，先点「重新采集」。已登录的游戏不会补发上次登录响应，达·芬奇工房也不会替你重启游戏。</p>
        <p>成功后保存到当前配置档，请留意上次采集时间。「取消同步」不会清除已保存的账号资料。</p>
        <dl className="chaldea-help-faq">
          <div><dt>游戏维护中？</dt><dd>先取消，维护结束后再采集并登录。</dd></div>
          <div><dt>一直等待？</dt><dd>检查客户端、网络与 VPN 是否正确；确认开始等待后已重新登录，仍无结果可取消后重试。</dd></div>
          <div><dt>要换账号？</dt><dd>先取消同步，再切换或新建对应的达·芬奇工房配置档，重新采集。</dd></div>
        </dl>
      </section>
      <Text as="p" size="1" color="gray" className="chaldea-help-privacy">请勿公开分享原始登录响应或访问令牌。</Text>
    </div>
  </details>;
}
