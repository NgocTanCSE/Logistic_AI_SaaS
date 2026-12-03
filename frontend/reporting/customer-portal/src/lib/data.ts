import api from './api';
import { createMockRepository, createRestRepository } from './mock';
import type { MockRepository, RequestFn } from './mock';

/**
 * Single entry point for customer portal data.
 *
 * `NEXT_PUBLIC_DATA_SOURCE` defaults to `mock` so the deployed demo works with
 * no backend. Set it to `api` (plus `NEXT_PUBLIC_API_URL`) once the Rust or
 * NestJS backend is reachable.
 */

export const dataSource: 'mock' | 'api' =
  process.env.NEXT_PUBLIC_DATA_SOURCE === 'api' ? 'api' : 'mock';

export const isMockDataSource = dataSource === 'mock';

const request: RequestFn = async (method, path, body, query) => {
  // `query` là tham số thứ 4 của RequestFn; axios nhận qua `params`, không phải
  // ghép vào body (GET body sẽ bị bỏ và filter mất tác dụng).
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
