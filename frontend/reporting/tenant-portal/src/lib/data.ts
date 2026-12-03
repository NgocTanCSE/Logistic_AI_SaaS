import api from './api';
import { createMockRepository, createRestRepository } from './mock';
import type { MockRepository, RequestFn } from './mock';

/**
 * Single entry point for tenant data.
 *
 * `NEXT_PUBLIC_DATA_SOURCE` is inlined at **build** time. It therefore has to be
 * a Docker build arg (`ARG NEXT_PUBLIC_DATA_SOURCE`) — setting it in
 * `docker-compose.yml` `environment:` has no effect on the browser bundle.
 * Defaults to `mock` so the static demo keeps working with no backend.
 */

export const dataSource: 'mock' | 'api' =
  process.env.NEXT_PUBLIC_DATA_SOURCE === 'api' ? 'api' : 'mock';

export const isMockDataSource = dataSource === 'mock';

const request: RequestFn = async (method, path, body, query) => {
  const response = await api.request({ method, url: path, data: body, params: query });
  return response.data;
};

export const data: MockRepository = isMockDataSource
  ? createMockRepository()
  : createRestRepository(request);

/** Demo-only helpers used by the reset button in the shell. */
export async function resetDemoData() {
  if (!isMockDataSource) {
    throw new Error('Reset chỉ khả dụng ở chế độ mock. Ở chế độ api, dữ liệu nằm trong database.');
  }
  await data.controls({ reset: true });
}

export async function simulateOutage(enabled: boolean) {
  if (!isMockDataSource) {
    throw new Error('Mô phỏng lỗi chỉ khả dụng ở chế độ mock.');
  }
  await data.controls({ failureRate: enabled ? 1 : 0 });
}
