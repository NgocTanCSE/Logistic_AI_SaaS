package main

import (
	"bytes"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"sync"
	"testing"
	"time"
)

func setupTest() {
	processed = sync.Map{}
	redisClient = nil
	dbPool = nil
	webhookAuthToken = "test-token"
	allowInsecureWebhooks = true
	// httptest chạy trên loopback; nới riêng cho test, production vẫn chặn.
	webhookURLValidator = func(raw string) error {
		u, err := url.Parse(raw)
		if err != nil {
			return err
		}
		switch u.Hostname() {
		case "127.0.0.1", "::1", "localhost":
			return nil
		}
		return validateWebhookURL(raw)
	}
}

func TestValidateWebhookURL_BlocksInternal(t *testing.T) {
	allowInsecureWebhooks = true
	blocked := []string{
		"http://127.0.0.1/hook",
		"http://localhost/hook",
		"http://169.254.169.254/latest/meta-data",
		"http://10.1.2.3/hook",
		"http://172.16.0.5/hook",
		"http://192.168.1.10/hook",
		"http://2130706433/hook",
		"http://0x7f000001/hook",
		"http://0.0.0.0/hook",
		"http://[::1]/hook",
		"http://[fc00::1]/hook",
	}
	for _, raw := range blocked {
		if err := validateWebhookURL(raw); err == nil {
			t.Errorf("expected %s to be rejected", raw)
		}
	}
}

func TestValidateWebhookURL_BlocksBadScheme(t *testing.T) {
	allowInsecureWebhooks = true
	if err := validateWebhookURL("ftp://example.com/hook"); err == nil {
		t.Fatal("expected ftp scheme to be rejected")
	}
	if err := validateWebhookURL("http:///hook"); err == nil {
		t.Fatal("expected empty host to be rejected")
	}
}

func TestValidateWebhookURL_HTTPRequiresOptIn(t *testing.T) {
	allowInsecureWebhooks = false
	defer func() { allowInsecureWebhooks = true }()
	if err := validateWebhookURL("http://example.com/hook"); err == nil {
		t.Fatal("expected http to be rejected when ALLOW_INSECURE_WEBHOOKS is off")
	}
}

func TestAuthOK_ConstantTime(t *testing.T) {
	webhookAuthToken = "test-token"
	if !authOK("Bearer test-token") {
		t.Fatal("expected valid token to pass")
	}
	if authOK("Bearer wrong") {
		t.Fatal("expected wrong token to fail")
	}
	webhookAuthToken = ""
	if authOK("Bearer ") {
		t.Fatal("expected empty configured token to reject everything")
	}
	webhookAuthToken = "test-token"
}

func TestDeliverWebhook_Idempotency(t *testing.T) {
	setupTest()

	var requestCount int
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requestCount++
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	req := DeliveryRequest{
		Id:             "test-id-1",
		Url:            srv.URL,
		Event:          "test-event",
		IdempotencyKey: "test-key-123",
		Body:           map[string]interface{}{"msg": "hello"},
	}

	deliverWebhook(req)
	if requestCount != 1 {
		t.Fatalf("expected first request to be sent, got %d", requestCount)
	}

	deliverWebhook(req)
	if requestCount != 1 {
		t.Fatalf("expected duplicate request to be skipped, got %d requests total", requestCount)
	}
}

func TestDeliverWebhook_Retry(t *testing.T) {
	setupTest()

	var requestCount int
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requestCount++
		if requestCount == 1 {
			w.WriteHeader(http.StatusInternalServerError)
			return
		}
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	req := DeliveryRequest{
		Id:    "test-id-2",
		Url:   srv.URL,
		Event: "test-retry",
		Body:  map[string]interface{}{"msg": "retry"},
	}

	start := time.Now()
	deliverWebhook(req)
	duration := time.Since(start)

	if requestCount != 2 {
		t.Fatalf("expected 2 attempts (1 failure, 1 success), got %d", requestCount)
	}

	if duration < 2*time.Second {
		t.Fatalf("expected at least 2 seconds backoff, got %v", duration)
	}
}

func TestDeliverWebhook_HMACSignature(t *testing.T) {
	setupTest()

	var receivedSignature string
	secret := "my-secret-token"

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		receivedSignature = r.Header.Get("X-Webhook-Signature")
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	req := DeliveryRequest{
		Id:          "test-id-3",
		Url:         srv.URL,
		Event:       "test-hmac",
		SecretToken: secret,
		Body:        map[string]interface{}{"msg": "hmac test"},
	}

	deliverWebhook(req)

	payload, _ := json.Marshal(req.Body)
	mac := hmac.New(sha256.New, []byte(secret))
	mac.Write(payload)
	expectedSignature := hex.EncodeToString(mac.Sum(nil))

	if receivedSignature != expectedSignature {
		t.Fatalf("expected HMAC signature %s, got %s", expectedSignature, receivedSignature)
	}
}

func TestDeliverWebhook_NoSecretNoSignature(t *testing.T) {
	setupTest()

	var receivedSignature string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		receivedSignature = r.Header.Get("X-Webhook-Signature")
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	req := DeliveryRequest{
		Id:    "test-id-4",
		Url:   srv.URL,
		Event: "test-no-secret",
		Body:  map[string]interface{}{"msg": "no secret"},
	}

	deliverWebhook(req)

	if receivedSignature != "" {
		t.Fatalf("expected no signature header, got %s", receivedSignature)
	}
}

func TestDeliverWebhook_AllRetriesFail(t *testing.T) {
	setupTest()

	var requestCount int
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requestCount++
		w.WriteHeader(http.StatusInternalServerError)
	}))
	defer srv.Close()

	req := DeliveryRequest{
		Id:    "test-id-5",
		Url:   srv.URL,
		Event: "test-all-fail",
		Body:  map[string]interface{}{"msg": "fail"},
	}

	deliverWebhook(req)

	if requestCount != 5 {
		t.Fatalf("expected 5 attempts, got %d", requestCount)
	}
}

func TestDeliverWebhook_EventHeader(t *testing.T) {
	setupTest()

	var receivedEvent string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		receivedEvent = r.Header.Get("X-Webhook-Event")
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	req := DeliveryRequest{
		Id:    "test-id-6",
		Url:   srv.URL,
		Event: "order.delivered",
		Body:  map[string]interface{}{"orderId": "123"},
	}

	deliverWebhook(req)

	if receivedEvent != "order.delivered" {
		t.Fatalf("expected event header 'order.delivered', got '%s'", receivedEvent)
	}
}

func TestHealthEndpoint(t *testing.T) {
	setupTest()
	mux := setupRoutes()

	req, _ := http.NewRequest("GET", "/health", nil)
	w := httptest.NewRecorder()
	mux.ServeHTTP(w, req)

	if w.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", w.Code)
	}
}

func TestDeliverEndpoint(t *testing.T) {
	setupTest()
	mux := setupRoutes()

	body := DeliveryRequest{
		Id:    "test-id-7",
		Url:   "http://localhost:99999",
		Event: "test",
		Body:  map[string]interface{}{"key": "value"},
	}
	bodyBytes, _ := json.Marshal(body)

	req, _ := http.NewRequest("POST", "/deliver", bytes.NewBuffer(bodyBytes))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer test-token")
	w := httptest.NewRecorder()

	mux.ServeHTTP(w, req)

	// URL trỏ vào loopback bị chặn SSRF nên trả 400, không xếp hàng gửi.
	if w.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 for loopback url, got %d", w.Code)
	}
}

func TestDeliverEndpoint_Unauthorized(t *testing.T) {
	setupTest()
	mux := setupRoutes()

	body := DeliveryRequest{Url: "https://example.com/hook", Event: "test"}
	bodyBytes, _ := json.Marshal(body)

	req, _ := http.NewRequest("POST", "/deliver", bytes.NewBuffer(bodyBytes))
	req.Header.Set("Authorization", "Bearer wrong-token")
	w := httptest.NewRecorder()

	mux.ServeHTTP(w, req)

	if w.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401, got %d", w.Code)
	}
}
