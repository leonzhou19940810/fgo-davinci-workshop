import { useEffect, useRef, useState } from "react";
import { Button, Dialog, Flex, Select, Text } from "@radix-ui/themes";
import { invoke } from "../../tauri";
import type { ChapterMap } from "../../types/questGuide";

export function QuestMapDialog({ id, onPick }: { id: number; onPick: (id: number) => void }) {
  const [open, setOpen] = useState(false);
  const [map, setMap] = useState<ChapterMap>();
  const [spotId, setSpotId] = useState<number>();
  const [error, setError] = useState("");
  const [retry, setRetry] = useState(0);
  const [imageFailed, setImageFailed] = useState(false);
  const viewport = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    let live = true;
    invoke<ChapterMap>("get_cn_chapter_map", { questId: id }).then(data => {
      if (!live) return;
      const selected = data.spots.find(s => s.quests.some(q => q.id === id));
      setSpotId(selected?.id); setMap(data);
    }).catch(e => { if (live) setError(String(e)); });
    return () => { live = false; };
  }, [open, id, retry]);
  const spot = map?.spots.find(s => s.id === spotId);

  useEffect(() => {
    const el = viewport.current;
    if (!el || !spot || !map?.height) return;
    const y = spot.y / map.height * el.scrollHeight;
    if (y < el.scrollTop + 12 || y > el.scrollTop + el.clientHeight - 12) {
      el.scrollTop = y - el.clientHeight / 2;
    }
  }, [map, spot]);

  return <Dialog.Root open={open} onOpenChange={value => {
    if (value) {
      setMap(undefined);
      setError("");
      setImageFailed(false);
    }
    setOpen(value);
  }}>
    <Dialog.Trigger><Button variant="soft" size="1">地图选关</Button></Dialog.Trigger>
    <Dialog.Content maxWidth="720px" className="quest-map-dialog">
      <Dialog.Title>{map?.war ?? "章节地图"}</Dialog.Title>
      <Dialog.Description size="2" color="gray">选择地点后可查看该处的主线、自由关卡及其他关卡。</Dialog.Description>
      {!map && !error && <Text role="status">正在读取地图…</Text>}
      {error && <Flex align="center" gap="2"><Text role="alert">{error}</Text><Button onClick={() => { setError(""); setRetry(n => n + 1); }}>重试</Button></Flex>}
      {map && <>
        {map.image && map.width > 0 && map.height > 0 && !imageFailed && (
          <div className="quest-map-scroll" ref={viewport}>
            <div className="quest-map-canvas" style={{ aspectRatio: `${map.width}/${map.height}` }}>
              <img src={map.image} alt={`${map.war}地图`} referrerPolicy="no-referrer" onError={() => setImageFailed(true)} />
              {map.spots.filter(s => s.x >= 0 && s.y >= 0 && s.x <= map.width && s.y <= map.height).map(s => (
                <button key={s.id} type="button" className="quest-map-node" aria-label={s.name} title={s.name}
                  aria-pressed={s.id === spotId} style={{ left: `${s.x * 100 / map.width}%`, top: `${s.y * 100 / map.height}%` }}
                  onClick={() => setSpotId(s.id)} />
              ))}
            </div>
          </div>
        )}
        {imageFailed && <Text as="p" size="1" color="gray">底图加载失败，可从地点列表选关。</Text>}
        {spot && <Flex direction="column" gap="2" mt="3">
          <Select.Root value={String(spot.id)} onValueChange={v => setSpotId(Number(v))}>
            <Select.Trigger aria-label="地图地点" /><Select.Content>{map.spots.map(s =>
              <Select.Item key={s.id} value={String(s.id)}>{s.name || String(s.id)}</Select.Item>)}</Select.Content>
          </Select.Root>
          <Flex gap="2" wrap="wrap">{spot.quests.map(q => (
            <Button key={q.id} size="2" variant={q.id === id ? "soft" : "outline"} onClick={() => { setOpen(false); onPick(q.id); }}>
              {q.kind === "main" ? "主线 · " : q.kind === "free" ? "自由 · " : ""}{q.name || q.id}
            </Button>
          ))}</Flex>
        </Flex>}
      </>}
      <Flex justify="end" mt="3"><Dialog.Close><Button variant="soft" color="gray">关闭</Button></Dialog.Close></Flex>
    </Dialog.Content>
  </Dialog.Root>;
}
