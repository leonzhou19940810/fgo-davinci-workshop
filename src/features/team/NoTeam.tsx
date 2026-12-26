import { Button, Flex, Spinner, Text } from "@radix-ui/themes";

/** Without a team every edit is lost, so say why instead of showing empty slots. */
export function NoTeam({ error, loaded, onRetry, onCreate }: {
  error: string | null;
  loaded: boolean;
  onRetry: () => void;
  onCreate: () => void;
}) {
  if (!error && !loaded) return <Spinner size="3" />;
  return (
    <Flex direction="column" align="center" gap="3">
      {error
        ? <Text size="2" color="red" role="alert">{error}</Text>
        : <Text size="2" color="gray">还没有队伍，新建一个就能开始编队。</Text>}
      <Button onClick={loaded ? onCreate : onRetry}>{loaded ? "新建队伍" : "重新读取"}</Button>
    </Flex>
  );
}
