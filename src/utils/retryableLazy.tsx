import {
  createContext,
  lazy,
  useContext,
  type ComponentProps,
  type ComponentType,
  type LazyExoticComponent,
} from "react";

// Matches React.lazy's contravariant component constraint without losing prop types.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type LazyComponent = ComponentType<any>;

export const LazyRetryContext = createContext(0);

/**
 * Wraps React.lazy so a rejected dynamic import only retries when the enclosing
 * LazyPageErrorBoundary advances the retry generation (via Retry or remount),
 * while still allowing React to surface the rejection during Suspense wake-up.
 */
export function retryableLazy<T extends LazyComponent>(
  loader: () => Promise<{ default: T }>,
) {
  let cachedVersion = -1;
  let cached: LazyExoticComponent<T> | null = null;
  let failed = false;

  return function RetryableLazyComponent(props: ComponentProps<T>) {
    const version = useContext(LazyRetryContext);
    if (!cached || (failed && version !== cachedVersion)) {
      cachedVersion = version;
      failed = false;
      cached = lazy(() =>
        Promise.resolve()
          .then(loader)
          .catch((error) => {
            failed = true;
            throw error;
          }),
      );
    }
    const Loaded = cached as ComponentType<ComponentProps<T>>;
    return <Loaded {...props} />;
  };
}
