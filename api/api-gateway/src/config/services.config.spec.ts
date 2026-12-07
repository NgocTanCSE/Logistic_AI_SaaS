import { shouldUseRust, matchRoute } from './services.config';

/**
 * Canary Rust: quyết định phải ổn định và chỉ chuyển route đã khai.
 *
 * Nếu phân bổ đổi giữa hai request, cùng một tenant sẽ đọc từ Nest rồi ghi sang
 * Rust — đây là lỗi dữ liệu tệ nhất khi cutover, nên test khoá tính ổn định.
 */
describe('shouldUseRust', () => {
  const original = { ...process.env };

  afterEach(() => {
    process.env = { ...original };
  });

  function load(prefixes: string, percent: string) {
    process.env.RUST_PREFIXES = prefixes;
    process.env.RUST_CANARY_PERCENT = percent;
    // Module đọc env lúc import, nên nạp lại bằng jest.isolateModules.
    let loaded: typeof import('./services.config');
    jest.isolateModules(() => {
      loaded = require('./services.config');
    });
    return loaded!;
  }

  it('không chuyển gì khi chưa khai tiền tố', () => {
    const mod = load('', '100');
    expect(mod.shouldUseRust('/orders', 'demo_logistics_vn')).toBe(false);
  });

  it('không chuyển gì khi tỉ lệ 0', () => {
    const mod = load('/orders', '0');
    expect(mod.shouldUseRust('/orders', 'demo_logistics_vn')).toBe(false);
  });

  it('chuyển toàn bộ khi tỉ lệ 100 và tiền tố khớp', () => {
    const mod = load('/orders', '100');
    expect(mod.shouldUseRust('/orders', 'demo')).toBe(true);
    expect(mod.shouldUseRust('/orders/SLG-1/status', 'demo')).toBe(true);
  });

  it('không chuyển path ngoài tiền tố đã khai', () => {
    const mod = load('/orders', '100');
    expect(mod.shouldUseRust('/inventory', 'demo')).toBe(false);
    // Ranh giới segment: `/ordersx` không được khớp `/orders`.
    expect(mod.shouldUseRust('/ordersx', 'demo')).toBe(false);
  });

  it('phân bổ ổn định cho cùng tenant + path', () => {
    const mod = load('/orders', '50');
    const first = mod.shouldUseRust('/orders', 'demo_logistics_vn');
    for (let index = 0; index < 20; index += 1) {
      expect(mod.shouldUseRust('/orders', 'demo_logistics_vn')).toBe(first);
    }
  });

  it('canary 50% chia đều xấp xỉ, không dồn một phía', () => {
    const mod = load('/orders', '50');
    const tenants = Array.from({ length: 200 }, (_, index) => `tenant_${index}`);
    const rust = tenants.filter((slug) => mod.shouldUseRust('/orders', slug)).length;
    expect(rust).toBeGreaterThan(60);
    expect(rust).toBeLessThan(140);
  });

  it('super admin không có tenant vẫn phân bổ ổn định', () => {
    const mod = load('/orders', '50');
    const first = mod.shouldUseRust('/orders');
    expect(mod.shouldUseRust('/orders')).toBe(first);
  });

  it('gps và webhook giờ trỏ về rust-api, không còn service Go', () => {
    // Sau khi gộp, hai nhóm route này cùng trỏ về binary Rust. URL của rule
    // không phụ thuộc biến môi trường nên test không cần dựng gateway.
    expect(matchRoute('/api/v1/gps/ingest')?.service).toBe('gps-ingestion');
    expect(matchRoute('/api/v1/inbound/webhooks/deliver')?.service).toBe('webhook-service');
    expect(matchRoute('/api/v1/inbound/webhooks/deliver')?.mapPath).toBeUndefined();
  });

  it('AI và routing giờ trỏ về rust-api, không cần rewrite path', () => {
    // Rust phục vụ đúng `/api/v1/ai/v1/*` và `/api/v1/routing/solve`.
    expect(matchRoute('/api/v1/ai/v1/chat')?.service).toBe('ai-worker');
    expect(matchRoute('/api/v1/ai/v1/chat')?.mapPath).toBeUndefined();
    expect(matchRoute('/api/v1/routing/solve')?.service).toBe('ai-worker');
    expect(matchRoute('/api/v1/routing/solve')?.mapPath).toBeUndefined();
    // `/ai/models` vẫn là route hợp đồng Nest (không phải AI worker).
    expect(matchRoute('/api/v1/ai/models')?.service).toBe('core-api');
  });

  it('matchRoute vẫn giữ luật dài nhất thắng', () => {
    expect(matchRoute('/api/v1/gps/ingest')?.service).toBe('gps-ingestion');
    expect(matchRoute('/api/v1/orders/abc')?.service).toBe('core-api');
  });
});
