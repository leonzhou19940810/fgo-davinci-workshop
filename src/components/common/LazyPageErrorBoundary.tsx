import { Button, Flex, Text } from "@radix-ui/themes";
import { Component, type ReactNode } from "react";
import { LazyRetryContext } from "../../utils/retryableLazy";

let nextRetryGeneration = 0;

interface LazyPageErrorBoundaryProps {
  resetKey: string;
  secondaryActionLabel?: string;
  onSecondaryAction?: () => void;
  children: ReactNode;
}

interface LazyPageErrorBoundaryState {
  hasError: boolean;
  errorMessage: string;
  retryVersion: number;
}

export class LazyPageErrorBoundary extends Component<
  LazyPageErrorBoundaryProps,
  LazyPageErrorBoundaryState
> {
  state: LazyPageErrorBoundaryState = {
    hasError: false,
    errorMessage: "",
    retryVersion: ++nextRetryGeneration,
  };

  static getDerivedStateFromError(error: unknown): Partial<LazyPageErrorBoundaryState> {
    const message = error instanceof Error ? error.message : String(error ?? "");
    return { hasError: true, errorMessage: message };
  }

  componentDidUpdate(prevProps: LazyPageErrorBoundaryProps) {
    if (this.state.hasError && prevProps.resetKey !== this.props.resetKey) {
      this.setState({
        hasError: false,
        errorMessage: "",
        retryVersion: ++nextRetryGeneration,
      });
    }
  }

  private handleRetry = () => {
    this.setState({
      hasError: false,
      errorMessage: "",
      retryVersion: ++nextRetryGeneration,
    });
  };

  private handleSecondaryAction = () => {
    this.setState({
      hasError: false,
      errorMessage: "",
      retryVersion: ++nextRetryGeneration,
    });
    this.props.onSecondaryAction?.();
  };

  render() {
    if (!this.state.hasError) {
      return (
        <LazyRetryContext.Provider value={this.state.retryVersion}>
          {this.props.children}
        </LazyRetryContext.Provider>
      );
    }
    return (
      <Flex
        direction="column"
        align="center"
        justify="center"
        gap="3"
        role="alert"
        style={{ flex: 1, minHeight: 240, padding: 24, textAlign: "center" }}
      >
        <Text size="3" weight="bold">页面加载失败</Text>
        <Text size="2" color="gray">
          {this.state.errorMessage || "加载该功能模块时出现异常，状态栏与后台任务不受影响。"}
        </Text>
        <Flex gap="2" wrap="wrap" justify="center">
          <Button size="2" onClick={this.handleRetry}>重试加载</Button>
          {this.props.onSecondaryAction && (
            <Button size="2" variant="soft" color="gray" onClick={this.handleSecondaryAction}>
              {this.props.secondaryActionLabel ?? "返回主页"}
            </Button>
          )}
          <Button size="2" variant="soft" color="gray" onClick={() => window.location.reload()}>
            刷新界面
          </Button>
        </Flex>
      </Flex>
    );
  }
}
