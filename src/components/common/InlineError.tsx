import { ExclamationTriangleIcon } from "@radix-ui/react-icons";
import { Button, Callout, Flex } from "@radix-ui/themes";

interface InlineErrorProps {
  message: string | null | undefined;
  onRetry?: () => void;
  retryLabel?: string;
  className?: string;
}

export function InlineError({
  message,
  onRetry,
  retryLabel = "重试",
  className,
}: InlineErrorProps) {
  if (!message) return null;
  return (
    <Callout.Root color="red" size="1" role="alert" className={className}>
      <Callout.Icon>
        <ExclamationTriangleIcon />
      </Callout.Icon>
      <Flex align="center" justify="between" gap="3" wrap="wrap" style={{ flex: 1 }}>
        <Callout.Text>{message}</Callout.Text>
        {onRetry && (
          <Button type="button" size="1" variant="soft" color="red" onClick={onRetry}>
            {retryLabel}
          </Button>
        )}
      </Flex>
    </Callout.Root>
  );
}
