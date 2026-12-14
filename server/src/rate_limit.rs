use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::config::RateLimitConfig;
use crate::crypto::hash_identifier_for_bucket;

const MAX_TRACKED_BUCKETS: usize = 50_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitExceeded {
    pub retry_after_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum BucketKey {
    LoginIp(IpAddr),
    LoginEmail(String),
    RecoveryIp(IpAddr),
    RecoveryEmail(String),
    RegisterIp(IpAddr),
    DeviceLinkStartIp(IpAddr),
    DeviceLinkExchangeIp(IpAddr),
    DeviceLinkExchangeRequest(Uuid),
}

#[derive(Debug)]
pub struct RateLimiter {
    config: RateLimitConfig,
    buckets: Mutex<HashMap<BucketKey, VecDeque<Instant>>>,
}

impl RateLimiter {
    pub fn new(config: RateLimitConfig) -> Self {
        Self {
            config,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn config(&self) -> &RateLimitConfig {
        &self.config
    }

    /// Verifica limite de cadastro por IP e registra a tentativa se permitida.
    pub fn check_and_record_register(&self, ip: IpAddr) -> Result<(), RateLimitExceeded> {
        self.check_and_record_register_at(ip, Instant::now())
    }

    pub fn check_and_record_register_at(
        &self,
        ip: IpAddr,
        now: Instant,
    ) -> Result<(), RateLimitExceeded> {
        let key = BucketKey::RegisterIp(ip);
        let mut guard = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        prune_if_needed(&mut guard, self.config.window, now);
        check_bucket(
            &mut guard,
            &key,
            self.config.register_max_per_ip,
            self.config.window,
            now,
        )?;
        record_bucket(&mut guard, key, now);
        Ok(())
    }

    /// Verifica limites de login (por IP e por e-mail normalizado) antes de executar Argon2id.
    /// Registra imediatamente a tentativa por IP; falhas por e-mail são registradas via
    /// `record_login_failure` e zeradas em sucesso via `reset_login_email`.
    pub fn check_and_record_login_attempt(
        &self,
        ip: IpAddr,
        normalized_email: &str,
    ) -> Result<(), RateLimitExceeded> {
        self.check_and_record_login_attempt_at(ip, normalized_email, Instant::now())
    }

    pub fn check_and_record_login_attempt_at(
        &self,
        ip: IpAddr,
        normalized_email: &str,
        now: Instant,
    ) -> Result<(), RateLimitExceeded> {
        let ip_key = BucketKey::LoginIp(ip);
        let email_key =
            BucketKey::LoginEmail(hash_identifier_for_bucket("login", normalized_email));

        let mut guard = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        prune_if_needed(&mut guard, self.config.window, now);

        let ip_check = check_bucket(
            &mut guard,
            &ip_key,
            self.config.login_max_per_ip,
            self.config.window,
            now,
        );
        let email_check = check_bucket(
            &mut guard,
            &email_key,
            self.config.login_max_per_email,
            self.config.window,
            now,
        );
        combine_checks(ip_check, email_check)?;

        record_bucket(&mut guard, ip_key, now);
        Ok(())
    }

    pub fn record_login_failure(&self, normalized_email: &str) {
        self.record_login_failure_at(normalized_email, Instant::now());
    }

    pub fn record_login_failure_at(&self, normalized_email: &str, now: Instant) {
        let email_key =
            BucketKey::LoginEmail(hash_identifier_for_bucket("login", normalized_email));
        let mut guard = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        prune_if_needed(&mut guard, self.config.window, now);
        record_bucket(&mut guard, email_key, now);
    }

    pub fn reset_login_email(&self, normalized_email: &str) {
        let email_key =
            BucketKey::LoginEmail(hash_identifier_for_bucket("login", normalized_email));
        let mut guard = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&email_key);
    }

    /// Verifica e registra tentativa de recuperação por IP e por e-mail normalizado.
    /// Toda tentativa de recuperação é contabilizada, independentemente de sucesso ou falha.
    pub fn check_and_record_recovery_attempt(
        &self,
        ip: IpAddr,
        normalized_email: &str,
    ) -> Result<(), RateLimitExceeded> {
        self.check_and_record_recovery_attempt_at(ip, normalized_email, Instant::now())
    }

    pub fn check_and_record_recovery_attempt_at(
        &self,
        ip: IpAddr,
        normalized_email: &str,
        now: Instant,
    ) -> Result<(), RateLimitExceeded> {
        let ip_key = BucketKey::RecoveryIp(ip);
        let email_key =
            BucketKey::RecoveryEmail(hash_identifier_for_bucket("recovery", normalized_email));

        let mut guard = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        prune_if_needed(&mut guard, self.config.window, now);

        let ip_check = check_bucket(
            &mut guard,
            &ip_key,
            self.config.recovery_max_per_ip,
            self.config.window,
            now,
        );
        let email_check = check_bucket(
            &mut guard,
            &email_key,
            self.config.recovery_max_per_email,
            self.config.window,
            now,
        );
        combine_checks(ip_check, email_check)?;

        record_bucket(&mut guard, ip_key, now);
        record_bucket(&mut guard, email_key, now);
        Ok(())
    }

    /// Limita criação de novas tentativas de vínculo de dispositivo por IP.
    pub fn check_and_record_device_link_start(&self, ip: IpAddr) -> Result<(), RateLimitExceeded> {
        self.check_and_record_device_link_start_at(ip, Instant::now())
    }

    pub fn check_and_record_device_link_start_at(
        &self,
        ip: IpAddr,
        now: Instant,
    ) -> Result<(), RateLimitExceeded> {
        let key = BucketKey::DeviceLinkStartIp(ip);
        let mut guard = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        prune_if_needed(&mut guard, self.config.window, now);
        check_bucket(
            &mut guard,
            &key,
            self.config.device_link_start_max_per_ip,
            self.config.window,
            now,
        )?;
        record_bucket(&mut guard, key, now);
        Ok(())
    }

    /// Limita troca do código de vínculo de dispositivo por IP e por `request_id`.
    pub fn check_and_record_device_link_exchange(
        &self,
        ip: IpAddr,
        request_id: Uuid,
    ) -> Result<(), RateLimitExceeded> {
        self.check_and_record_device_link_exchange_at(ip, request_id, Instant::now())
    }

    pub fn check_and_record_device_link_exchange_at(
        &self,
        ip: IpAddr,
        request_id: Uuid,
        now: Instant,
    ) -> Result<(), RateLimitExceeded> {
        let ip_key = BucketKey::DeviceLinkExchangeIp(ip);
        let req_key = BucketKey::DeviceLinkExchangeRequest(request_id);

        let mut guard = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        prune_if_needed(&mut guard, self.config.window, now);

        let ip_check = check_bucket(
            &mut guard,
            &ip_key,
            self.config.device_link_exchange_max_per_ip,
            self.config.window,
            now,
        );
        let req_check = check_bucket(
            &mut guard,
            &req_key,
            self.config.device_link_exchange_max_per_request,
            self.config.window,
            now,
        );
        combine_checks(ip_check, req_check)?;

        record_bucket(&mut guard, ip_key, now);
        record_bucket(&mut guard, req_key, now);
        Ok(())
    }
}

fn combine_checks(
    a: Result<(), RateLimitExceeded>,
    b: Result<(), RateLimitExceeded>,
) -> Result<(), RateLimitExceeded> {
    match (a, b) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e1), Err(e2)) => Err(RateLimitExceeded {
            retry_after_secs: e1.retry_after_secs.max(e2.retry_after_secs),
        }),
        (Err(e), Ok(())) | (Ok(()), Err(e)) => Err(e),
    }
}

fn check_bucket(
    buckets: &mut HashMap<BucketKey, VecDeque<Instant>>,
    key: &BucketKey,
    limit: u32,
    window: Duration,
    now: Instant,
) -> Result<(), RateLimitExceeded> {
    let Some(entries) = buckets.get_mut(key) else {
        return Ok(());
    };
    evict_expired(entries, window, now);
    if entries.is_empty() {
        buckets.remove(key);
        return Ok(());
    }
    if entries.len() >= limit as usize {
        let oldest = *entries.front().expect("entries não está vazio");
        let elapsed = now.saturating_duration_since(oldest);
        let remaining = window.saturating_sub(elapsed);
        let retry_after_secs = remaining
            .as_secs()
            .saturating_add(u64::from(remaining.subsec_nanos() > 0))
            .max(1);
        return Err(RateLimitExceeded { retry_after_secs });
    }
    Ok(())
}

fn record_bucket(
    buckets: &mut HashMap<BucketKey, VecDeque<Instant>>,
    key: BucketKey,
    now: Instant,
) {
    buckets.entry(key).or_default().push_back(now);
}

fn evict_expired(entries: &mut VecDeque<Instant>, window: Duration, now: Instant) {
    while let Some(&front) = entries.front() {
        if now.saturating_duration_since(front) >= window {
            entries.pop_front();
        } else {
            break;
        }
    }
}

fn prune_if_needed(
    buckets: &mut HashMap<BucketKey, VecDeque<Instant>>,
    window: Duration,
    now: Instant,
) {
    if buckets.len() < MAX_TRACKED_BUCKETS {
        return;
    }
    buckets.retain(|_, entries| {
        evict_expired(entries, window, now);
        !entries.is_empty()
    });
    if buckets.len() >= MAX_TRACKED_BUCKETS {
        buckets.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use super::*;

    fn test_limiter() -> RateLimiter {
        RateLimiter::new(RateLimitConfig {
            window: Duration::from_secs(60),
            login_max_per_email: 3,
            login_max_per_ip: 5,
            recovery_max_per_email: 2,
            recovery_max_per_ip: 4,
            register_max_per_ip: 2,
            device_link_start_max_per_ip: 2,
            device_link_exchange_max_per_ip: 4,
            device_link_exchange_max_per_request: 2,
        })
    }

    #[test]
    fn limits_login_by_email_and_resets_after_window_or_success() {
        let limiter = test_limiter();
        let ip1 = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1));
        let ip2 = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));
        let start = Instant::now();

        for i in 0..3 {
            let ip = if i % 2 == 0 { ip1 } else { ip2 };
            assert!(limiter
                .check_and_record_login_attempt_at(ip, "alice@example.com", start)
                .is_ok());
            limiter.record_login_failure_at("alice@example.com", start);
        }

        // 4ª tentativa com o mesmo e-mail (mesmo vindo de outro IP) é bloqueada.
        let blocked = limiter
            .check_and_record_login_attempt_at(
                IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)),
                "alice@example.com",
                start + Duration::from_secs(10),
            )
            .unwrap_err();
        assert_eq!(blocked.retry_after_secs, 50);

        // Após a janela expirar, volta a permitir.
        assert!(limiter
            .check_and_record_login_attempt_at(
                ip1,
                "alice@example.com",
                start + Duration::from_secs(61)
            )
            .is_ok());
    }

    #[test]
    fn limits_login_by_ip_across_different_emails() {
        let limiter = test_limiter();
        let ip = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1));
        let now = Instant::now();

        for idx in 0..5 {
            let email = format!("user{idx}@example.com");
            assert!(limiter
                .check_and_record_login_attempt_at(ip, &email, now)
                .is_ok());
        }

        let err = limiter
            .check_and_record_login_attempt_at(ip, "user99@example.com", now)
            .unwrap_err();
        assert!(err.retry_after_secs >= 1 && err.retry_after_secs <= 60);
    }

    #[test]
    fn limits_recovery_by_email_and_ip() {
        let limiter = test_limiter();
        let ip1 = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        let ip2 = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
        let now = Instant::now();

        assert!(limiter
            .check_and_record_recovery_attempt_at(ip1, "bob@example.com", now)
            .is_ok());
        assert!(limiter
            .check_and_record_recovery_attempt_at(ip2, "bob@example.com", now)
            .is_ok());
        // 3ª tentativa para bob@example.com bloqueada (limite por e-mail = 2)
        assert!(limiter
            .check_and_record_recovery_attempt_at(
                IpAddr::V4(Ipv4Addr::new(192, 0, 2, 3)),
                "bob@example.com",
                now
            )
            .is_err());
    }

    #[test]
    fn limits_device_link_start_and_exchange() {
        let limiter = test_limiter();
        let ip1 = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10));
        let ip2 = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 11));
        let req_id = Uuid::new_v4();
        let now = Instant::now();

        assert!(limiter
            .check_and_record_device_link_start_at(ip1, now)
            .is_ok());
        assert!(limiter
            .check_and_record_device_link_start_at(ip1, now)
            .is_ok());
        assert!(limiter
            .check_and_record_device_link_start_at(ip1, now)
            .is_err());

        assert!(limiter
            .check_and_record_device_link_exchange_at(ip1, req_id, now)
            .is_ok());
        assert!(limiter
            .check_and_record_device_link_exchange_at(ip2, req_id, now)
            .is_ok());
        assert!(limiter
            .check_and_record_device_link_exchange_at(ip2, req_id, now)
            .is_err());
    }
}
