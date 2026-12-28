import { ManualCaptureImportDialog } from "../packet-capture/ManualCaptureImportDialog";
import { BondCalculatorView, type CalculatorProps } from "./BondCalculatorView";
import { useEffect, useState } from "react";
import { Badge, Button, Flex, Spinner, Text } from "@radix-ui/themes";
import { ReloadIcon } from "@radix-ui/react-icons";
import { PageHeader } from "../../components/common/PageHeader";
import { FooterNote } from "../../components/common/FooterNote";
import { TaskActionButton } from "../../components/common/TaskActionButton";
import { CaptureAuthorization } from "../packet-capture/CaptureAuthorization";
import { CaptureClientPicker } from "../packet-capture/CaptureClientPicker";
import { ChaldeaAccountView } from "./ChaldeaAccountView";
import { ChaldeaSyncHelp } from "./ChaldeaSyncHelp";
import { useChaldeaSync } from "./useChaldeaSync";
import { YearReviewDialog } from "./YearReviewDialog";

export function ChaldeaSyncPage({ onBack, onNavigationLockChange, initialCalculator, ...calculatorProps }: CalculatorProps & { initialCalculator?: boolean; onBack: () => void; onNavigationLockChange?: (locked: boolean) => void }) {
  const sync = useChaldeaSync();
  const [importOpen, setImportOpen] = useState(false);
  const [calculator, setCalculator] = useState(initialCalculator ?? false);
  const importButton = <Button variant="soft" onClick={() => setImportOpen(true)}>手动导入抓包</Button>;
  const [dismissedAuthId, setDismissedAuthId] = useState<string | null>(null);
  const workspace = sync.workspace;
  const authorization = sync.authorization;
  const authOpen = Boolean(authorization && dismissedAuthId !== authorization.requestId);
  const snapshot = workspace?.snapshot;
  const setup = workspace?.phase === "setupRequired";
  const compatibility = workspace?.compatibility;
  useEffect(() => { onNavigationLockChange?.(sync.navigationLocked); }, [sync.navigationLocked, onNavigationLockChange]);
  useEffect(() => () => onNavigationLockChange?.(false), [onNavigationLockChange]);
  return <main className="main-content-inner workspace-page chaldea-page" aria-label="同步迦勒底">
    <PageHeader title="迦勒底" english="CHALDEA" onBack={onBack} backDisabled={sync.navigationLocked}><CaptureClientPicker capture={sync} /></PageHeader>
    <div className="chaldea-body">
      <Flex className="chaldea-intro" justify="between" align="center" gap="3" wrap="wrap">
        <div><Text as="div" size="3" weight="medium">本地账号资料</Text><Text as="div" size="1" color="gray" mt="1">同步优先读取已有采集记录；更新资料请先开始采集，再按提示重新登录。</Text></div>
        <Flex align="center" gap="3" wrap="wrap">
          <Badge variant="soft" color="gray">仅保存在本机</Badge>
          {snapshot && <YearReviewDialog />}
        </Flex>
      </Flex>
      <ChaldeaSyncHelp />
      {sync.initialLoading && <Flex gap="2" align="center" role="status"><Spinner size="1" /><Text size="2">正在读取本地账号资料…</Text></Flex>}
      {setup && <section className="chaldea-setup" aria-label="首次同步环境配置">
        <Text as="div" weight="medium">首次同步 · 确认环境配置</Text>
        <Text as="p" size="2">将配置所选模拟器中的 Reqable 抓包、系统证书和 VPN。Android 首次授权需要在模拟器内确认。</Text>
        <ol><li>检查所选 FGO 客户端与 Reqable。</li><li>配置 Reqable 证书，仅采集所选游戏客户端。</li><li>启动采集，等待你在游戏中正常重新登录。</li></ol>
        <Text size="1" color="gray">不会自动重启游戏，不执行出击或消耗道具。</Text>
        {compatibility && <dl className="chaldea-environment"><div><dt>Android</dt><dd>API {compatibility.androidApiLevel ?? "未知"}</dd></div><div><dt>Reqable</dt><dd>{compatibility.reqableInstalled ? compatibility.reqableVersion ?? "版本未知" : "尚未安装"}</dd></div><div><dt>Root</dt><dd>{compatibility.rootAlreadyAvailable ? "已可用" : "尚未确认"}</dd></div><div><dt>证书</dt><dd>{compatibility.certificateInstalled == null ? "待检查" : compatibility.certificateInstalled ? "已安装" : "尚未配置"}</dd></div></dl>}
      </section>}
      {workspace?.phase === "waiting" && <section className="chaldea-waiting" aria-label="等待游戏登录"><Spinner size="2" /><div><Text as="div" weight="medium">请在模拟器里正常重新登录 FGO</Text><Text as="div" size="2" color="gray" mt="1">收到本次登录数据后自动导入。游戏会保持打开，你可以随时取消。</Text></div></section>}
      {snapshot ? <ChaldeaAccountView key={`${snapshot.server}:${snapshot.accountId}`} snapshot={snapshot} initialCalculator={calculator} {...calculatorProps} />
        : calculator ? <BondCalculatorView onCommand={calculatorProps.onCommand} />
        : !sync.initialLoading && !setup && <section className="chaldea-empty-state"><span className="chaldea-empty-mark" aria-hidden="true">◇</span><Text as="div" size="3" weight="medium">尚未同步账号</Text><Text as="p" size="2" color="gray">同步后查看持有从者、概念礼装、道具、羁绊与冠位资料。</Text>
          <Flex gap="3" justify="center" wrap="wrap" mt="3">{importButton}<Button variant="outline" onClick={() => setCalculator(true)}>羁绊计算器</Button></Flex>
        </section>}
      {!!workspace?.warnings.length && <div className="chaldea-warnings" aria-label="同步提醒">{workspace.warnings.map((warning, index) => <Text key={index} as="p" size="2">{warning}</Text>)}</div>}
    </div>
    {importOpen && <ManualCaptureImportDialog onClose={() => setImportOpen(false)} onImported={result => {
      sync.acceptImport(result);
    }} />}
    {authorization && <CaptureAuthorization key={authorization.requestId} prompt={authorization} submit={sync.submitApiKey}
      open={authOpen} onOpenChange={open => setDismissedAuthId(open ? null : authorization.requestId)} />}
    <Flex className="page-footer chaldea-footer" gap="4" align="center">
      <FooterNote className="chaldea-status" role={sync.error || workspace?.phase === "error" ? "alert" : "status"}>{sync.error || workspace?.message || "账号资料与游戏中的即时状态可能不同，请留意采集时间。"}</FooterNote>
      {authorization && !authOpen && <Button variant="soft" onClick={() => setDismissedAuthId(null)}>手动输入 API key</Button>}
      {importButton}
      {!sync.canStop && !setup && <Button variant="ghost" color="gray" disabled={sync.initialLoading} onClick={() => void sync.sync(true)}><ReloadIcon />重新采集</Button>}
      <TaskActionButton label={sync.canStop ? "取消同步" : setup ? "确认配置并继续" : "同步迦勒底"} eyebrow={sync.canStop ? "CANCEL" : setup ? "CONFIRM" : "SYNC"}
        running={sync.canStop} disabled={sync.initialLoading || sync.operation === "stop" || workspace?.phase === "stopping"}
        onClick={() => void (sync.canStop ? sync.stop() : setup ? sync.confirmSetup() : sync.sync())} />
    </Flex>
  </main>;
}
