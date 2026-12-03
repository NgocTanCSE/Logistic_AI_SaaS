'use client';

import { useCallback, useEffect, useRef, useState } from 'react';

/**
 * Đọc dữ liệu từ cân điện tử / máy quét mã vạch qua Web Serial.
 *
 * Thiết bị thường gửi khung văn bản dạng `ST,GS,+0012.345kg` hoặc
 * `12.345\r\n`. Hook giữ nguyên chuỗi gốc trong `data` để gỡ lỗi và trích
 * trọng lượng gần nhất thành gram trong `weightGrams`.
 *
 * Không có thư viện ngoài: chỉ dùng Web Serial API (Chrome/Edge trên máy tính).
 */

/** Khung trọng lượng: số (cho phép dấu và phân cách thập phân) + đơn vị tuỳ chọn. */
const WEIGHT_PATTERN = /([+-]?\d+(?:[.,]\d+)?)\s*(kg|g)?/i;

/** Giới hạn hợp lý để bỏ qua nhiễu đường truyền (1 tấn). */
const MAX_GRAMS = 1_000_000;

/**
 * Chuyển một khung văn bản thành gram. Thiếu đơn vị thì hiểu là kg vì hầu hết
 * cân công nghiệp xuất kg. Trả `null` khi không tìm thấy số hợp lý.
 *
 * Một cổng serial có thể dùng chung cho cả máy quét mã vạch: khung chỉ có số
 * nguyên, không đơn vị, không phần thập phân (ví dụ `8935001234567`) bị coi là
 * mã vạch chứ không phải trọng lượng.
 */
function parseWeightGrams(raw: string): number | null {
  if (!raw) return null;
  const match = raw.match(WEIGHT_PATTERN);
  if (!match) return null;

  const numeric = match[1];
  const hasUnit = Boolean(match[2]);
  const hasDecimal = /[.,]/.test(numeric);
  if (!hasUnit && !hasDecimal) return null;

  const value = Number(numeric.replace(',', '.'));
  if (!Number.isFinite(value)) return null;

  const unit = (match[2] ?? 'kg').toLowerCase();
  const grams = Math.round(unit === 'g' ? value : value * 1000);
  if (!Number.isFinite(grams) || Math.abs(grams) > MAX_GRAMS) return null;
  return grams;
}

export type SerialPortState = {
  isConnected: boolean;
  /** Chuỗi thô gần nhất (giữ 200 ký tự cuối) để gỡ lỗi. */
  data: string;
  /** Trọng lượng đọc được, quy về gram. `null` khi chưa có khung hợp lệ. */
  weightGrams: number | null;
  error: string;
  connect: () => Promise<void>;
  disconnect: () => Promise<void>;
};

export function useSerialPort(): SerialPortState {
  const [isConnected, setIsConnected] = useState(false);
  const [data, setData] = useState<string>('');
  const [weightGrams, setWeightGrams] = useState<number | null>(null);
  const [error, setError] = useState<string>('');

  /** Cổng serial đang mở (null khi chưa kết nối). */
  const portRef = useRef<any>(null);
  /** Bộ đọc của cổng hiện tại (null khi vòng đọc đã dừng). */
  const readerRef = useRef<any>(null);
  /** true = đã yêu cầu dừng vòng đọc (hoặc chưa mở cổng). */
  const cancelledRef = useRef(true);
  const bufferRef = useRef('');
  const mountedRef = useRef(true);

  /** Đóng reader và cổng, đưa hook về trạng thái ngắt kết nối. */
  const disconnect = useCallback(async () => {
    // Bật cờ trước để vòng `while` trong connect() thoát ở lần lặp kế tiếp.
    cancelledRef.current = true;

    const reader = readerRef.current;
    readerRef.current = null;
    if (reader) {
      try {
        await reader.cancel();
      } catch {
        // Reader đã đóng hoặc cổng đã mất: không cần xử lý thêm.
      }
      try {
        reader.releaseLock();
      } catch {
        // Lock đã được nhả.
      }
    }

    const port = portRef.current;
    portRef.current = null;
    if (port) {
      try {
        await port.close();
      } catch {
        // Cổng đã đóng trước đó.
      }
    }

    if (mountedRef.current) {
      setIsConnected(false);
    }
  }, []);

  const connect = useCallback(async () => {
    // Đang có vòng đọc chạy: bỏ qua lần bấm lặp.
    if (!cancelledRef.current) return;

    if (typeof navigator === 'undefined' || !('serial' in navigator)) {
      setError('Trình duyệt không hỗ trợ Web Serial. Dùng Chrome hoặc Edge trên máy tính.');
      return;
    }

    let port: any = null;
    try {
      setError('');
      port = await (navigator as any).serial.requestPort();
      await port.open({ baudRate: 9600 });
    } catch (err: any) {
      if (mountedRef.current) {
        setError(err?.message ?? 'Không mở được cổng serial.');
      }
      if (port) {
        try {
          await port.close();
        } catch {
          // Cổng chưa mở xong.
        }
      }
      return;
    }

    portRef.current = port;
    cancelledRef.current = false;
    bufferRef.current = '';

    // Component đã unmount trong lúc chờ người dùng chọn cổng: đóng ngay,
    // không giữ thiết bị mở sau khi trang đã rời.
    if (!mountedRef.current) {
      cancelledRef.current = true;
      portRef.current = null;
      try {
        await port.close();
      } catch {
        // Cổng chưa mở xong.
      }
      return;
    }

    setIsConnected(true);

    let reader: any = null;
    try {
      reader = port.readable.getReader();
    } catch (err: any) {
      if (mountedRef.current) {
        setError(err?.message ?? 'Không tạo được bộ đọc trên cổng serial.');
      }
      await disconnect();
      return;
    }
    readerRef.current = reader;

    const decoder = new TextDecoder();

    while (!cancelledRef.current) {
      let chunk: { value?: Uint8Array; done: boolean };
      try {
        chunk = await reader.read();
      } catch (err: any) {
        // Chỉ báo lỗi khi người dùng chưa chủ động ngắt kết nối.
        if (!cancelledRef.current && mountedRef.current) {
          setError(`Mất kết nối cổng serial: ${err?.message ?? 'không đọc được dữ liệu.'}`);
        }
        break;
      }
      if (chunk.done) break;
      if (!chunk.value) continue;

      const text = decoder.decode(chunk.value, { stream: true });
      if (!text) continue;

      if (!mountedRef.current) break;
      setData((prev) => (prev + text).slice(-200));

      // Chỉ lấy khung cuối cùng (sau dấu xuống dòng gần nhất) để tránh đọc
      // nhầm số cũ khi thiết bị gửi nhiều khung trong một lần đọc.
      bufferRef.current = (bufferRef.current + text).slice(-200);
      const tail = bufferRef.current.split(/\r|\n/).filter((line) => line.trim().length > 0).pop();
      if (tail) {
        const grams = parseWeightGrams(tail);
        if (grams !== null) setWeightGrams(grams);
      }
    }

    // Vòng đọc tự kết thúc (thiết bị rút hoặc lỗi): dọn reader + cổng.
    try {
      reader.releaseLock();
    } catch {
      // Lock đã được nhả trong disconnect().
    }
    if (readerRef.current === reader) readerRef.current = null;
    if (portRef.current === port) portRef.current = null;
    if (!cancelledRef.current) {
      cancelledRef.current = true;
      try {
        await port.close();
      } catch {
        // Cổng đã đóng.
      }
      if (mountedRef.current) {
        setIsConnected(false);
      }
    }
  }, [disconnect]);

  // Cleanup khi unmount: dừng vòng đọc và đóng cổng, tránh rò thiết bị.
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      void disconnect();
    };
  }, [disconnect]);

  return { isConnected, data, weightGrams, error, connect, disconnect };
}
