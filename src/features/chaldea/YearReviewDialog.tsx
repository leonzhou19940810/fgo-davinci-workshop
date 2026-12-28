import { useEffect, useRef, useState, type ReactElement } from "react";
import { Button, Dialog, Flex, IconButton, Spinner, Text } from "@radix-ui/themes";
import { Cross1Icon, DownloadIcon } from "@radix-ui/react-icons";
import { InlineError } from "../../components/common/InlineError";
import { invoke } from "../../tauri";
import type { YearReview, YearReviewResult } from "../../types/yearReview";
import { formatInvokeError } from "../../utils/formatInvokeError";
import { drawYearReview, yearReviewPng } from "./yearReviewCanvas";

type LoadState = { status: "loading" } | { status: "needsSync" } | { status: "error"; message: string } | { status: "ready"; review: YearReview };
type DrawState = { status: "drawing" } | { status: "done" } | { status: "error"; message: string };
type SaveState = { status: "idle" } | { status: "saving" } | { status: "saved"; path: string } | { status: "error"; message: string };

/** 入口按钮 + 弹窗。每次打开都重新向后端要一次数据。trigger 换入口样子；onOpenSync 给没同步过的人一个去处。 */
export function YearReviewDialog({ trigger, onOpenSync }: { trigger?: ReactElement; onOpenSync?: () => void }) {
  return <Dialog.Root>
    <Dialog.Trigger>{trigger ?? <Button type="button" variant="soft">星之年鉴</Button>}</Dialog.Trigger>
    <Dialog.Content maxWidth="600px" className="year-review-dialog" aria-describedby={undefined}>
      <Dialog.Close>
        <IconButton type="button" size="1" variant="ghost" color="gray" className="year-review-close" aria-label="关闭星之年鉴"><Cross1Icon /></IconButton>
      </Dialog.Close>
      <Dialog.Title size="4">星之年鉴</Dialog.Title>
      <YearReviewBody onOpenSync={onOpenSync} />
    </Dialog.Content>
  </Dialog.Root>;
}

function YearReviewBody({ onOpenSync }: { onOpenSync?: () => void }) {
  const [attempt, setAttempt] = useState(0);
  const [load, setLoad] = useState<LoadState>({ status: "loading" });
  useEffect(() => {
    let live = true;
    invoke<YearReviewResult>("get_year_review").then(
      result => { if (live) setLoad(result.status === "ready" ? { status: "ready", review: result.review } : { status: "needsSync" }); },
      reason => { if (live) setLoad({ status: "error", message: formatInvokeError(reason, "读取失败，请重试") }); },
    );
    return () => { live = false; };
  }, [attempt]);

  if (load.status === "loading") return <Flex className="year-review-placeholder" align="center" justify="center" role="status" aria-label="正在读取星之年鉴"><Spinner size="3" /></Flex>;
  if (load.status === "needsSync") return <Flex className="year-review-placeholder" direction="column" align="start" gap="3">
    <Text as="p" size="2">还没有召唤记录，请先点一次「同步迦勒底」</Text>
    {onOpenSync && <Button type="button" onClick={onOpenSync}>去同步</Button>}
  </Flex>;
  if (load.status === "error") return <InlineError message={load.message} retryLabel="重试" onRetry={() => { setLoad({ status: "loading" }); setAttempt(value => value + 1); }} />;
  return <YearReviewPreview review={load.review} />;
}

function YearReviewPreview({ review }: { review: YearReview }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const alive = useRef(true);
  const saving = useRef(false);
  const [drawAttempt, setDrawAttempt] = useState(0);
  const [draw, setDraw] = useState<DrawState>({ status: "drawing" });
  const [save, setSave] = useState<SaveState>({ status: "idle" });

  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let live = true;
    drawYearReview(canvas, review).then(
      () => { if (live) setDraw({ status: "done" }); },
      reason => { if (live) setDraw({ status: "error", message: formatInvokeError(reason, "图片生成失败，请重试") }); },
    );
    return () => { live = false; };
  }, [review, drawAttempt]);

  const saveImage = async () => {
    const canvas = canvasRef.current;
    if (!canvas || saving.current) return;
    saving.current = true;
    setSave({ status: "saving" });
    try {
      const path = await invoke<string | null>("save_year_review", { png: yearReviewPng(canvas) });
      if (alive.current) setSave(path ? { status: "saved", path } : { status: "idle" });
    } catch (reason) {
      if (alive.current) setSave({ status: "error", message: formatInvokeError(reason, "保存失败，请重试") });
    } finally {
      saving.current = false;
    }
  };

  return <>
    <div className="year-review-preview" data-state={draw.status}>
      {draw.status === "drawing" && <Flex className="year-review-drawing" align="center" justify="center" role="status" aria-label="正在生成长图"><Spinner size="3" /></Flex>}
      <canvas ref={canvasRef} className="year-review-canvas" role="img" aria-label="星之年鉴长图" />
    </div>
    {draw.status === "error" && <InlineError className="year-review-error" message={draw.message} retryLabel="重试" onRetry={() => { setDraw({ status: "drawing" }); setDrawAttempt(value => value + 1); }} />}
    {save.status === "error" && <InlineError className="year-review-error" message={save.message} retryLabel="重试" onRetry={() => void saveImage()} />}
    <Flex className="year-review-actions" align="center" justify="end" gap="3">
      {save.status === "saved" && <Text size="2" color="gray" className="year-review-saved" role="status">已保存到 {save.path}</Text>}
      <Button type="button" disabled={draw.status !== "done" || save.status === "saving"} loading={save.status === "saving"} onClick={() => void saveImage()}><DownloadIcon />保存图片</Button>
    </Flex>
  </>;
}
