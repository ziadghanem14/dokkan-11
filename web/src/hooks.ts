import { useCallback, useEffect, useRef, useState } from 'react';
import type { LoadState } from './components/ui';

/** Load async data with loading/error/ready states and a reload function. */
export function useLoad<T>(loader: () => Promise<T>, deps: unknown[] = []) {
  const [state, setState] = useState<LoadState<T>>({ status: 'loading' });
  const loaderRef = useRef(loader);
  loaderRef.current = loader;

  const reload = useCallback(async () => {
    setState({ status: 'loading' });
    try {
      const data = await loaderRef.current();
      setState({ status: 'ready', data });
    } catch (error) {
      setState({
        status: 'error',
        message: error instanceof Error ? error.message : 'خطأ غير متوقع',
      });
    }
  }, []);

  useEffect(() => {
    void reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);

  return { state, reload };
}
