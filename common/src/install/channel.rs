//! Which releases this build may take: the fork's own channel, never upstream's (docs/update-channel.md).
use crate::t;

/// Signed releases base URL of THIS build (the fork). Change this one constant to point at the fork's own
/// repository; see docs/update-channel.md. It must never point at upstream: an upstream release would silently
/// replace the fork's changes with the stock build.
pub const RELEASE_BASE: &str = "https://github.com/arkseastudio/WinRust/releases";

/// Upstream WinRust releases. Kept only so `update_channel_ready` can refuse them; never fetched.
pub const UPSTREAM_RELEASE_BASE: &str = "https://github.com/HuhDept/WinRust/releases";

/// The update channel name a signed manifest must declare (`channel <name>` line) to be accepted by this build.
/// Manifests without a channel line are accepted only when the signature key is already the fork's own.
pub const UPDATE_CHANNEL: &str = "arksea";

/// Upstream's ed25519 public key. While `update-key.pub` still holds this value the fork has no signing key of
/// its own, so automatic updates stay off instead of trusting upstream releases.
pub const UPSTREAM_UPDATE_KEY: &str = "2ffea97da86e818345b090cd5e3e13da95b39e8ef505266a60831aabb0ab1959";

/// This build's update public key (`update-key.pub` at the repository root, embedded at build time).
pub const UPDATE_KEY: &str = include_str!("../../../update-key.pub");

/// Pure part of `update_channel_ready`, split out for tests.
pub fn channel_ready(base: &str, key: &str) -> bool {
    let key = key.trim();
    base != UPSTREAM_RELEASE_BASE && key != UPSTREAM_UPDATE_KEY && key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// True only when this build has its own release location AND its own signing key. Until then every update
/// check refuses: a fork that still trusts upstream's key would be overwritten by the next upstream release.
pub fn update_channel_ready() -> bool {
    channel_ready(RELEASE_BASE, UPDATE_KEY)
}

/// What update checks answer while `update_channel_ready` is false.
pub fn update_not_configured() -> String {
    t!("Автообновление этой сборки не настроено: нет собственного ключа подписи.", "Automatic updates are not set up for this build yet: it has no signing key of its own.", ja: "このビルドでは自動更新がまだ設定されていません。自前の署名鍵がありません。", pt: "As atualizações automáticas ainda não estão configuradas nesta compilação: falta uma chave de assinatura própria.", zh: "此构建尚未设置自动更新：没有自己的签名密钥。", es: "Las actualizaciones automáticas aún no están configuradas en esta compilación: no tiene clave de firma propia.", de: "Automatische Updates sind für diesen Build noch nicht eingerichtet: Es gibt keinen eigenen Signaturschlüssel.", fr: "Les mises à jour automatiques ne sont pas encore configurées pour cette version : pas de clé de signature propre.", tr: "Bu derleme için otomatik güncelleme henüz ayarlanmadı: kendi imza anahtarı yok.", tw: "此組建尚未設定自動更新：沒有自己的簽章金鑰。", ko: "이 빌드에는 자동 업데이트가 아직 설정되지 않았습니다. 자체 서명 키가 없습니다.", uk: "Автооновлення цієї збірки ще не налаштовано: немає власного ключа підпису.").into()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_base_or_key_keeps_updates_off() {
        let own_key = "a".repeat(64);
        assert!(channel_ready(RELEASE_BASE, &own_key));
        assert!(!channel_ready(UPSTREAM_RELEASE_BASE, &own_key), "upstream location refused");
        assert!(!channel_ready(RELEASE_BASE, UPSTREAM_UPDATE_KEY), "upstream key refused");
        assert!(!channel_ready(RELEASE_BASE, "not-a-key"));
        assert!(!channel_ready(RELEASE_BASE, ""));
        // this checkout still carries upstream's key, so the shipped default must be off
        assert_eq!(update_channel_ready(), UPDATE_KEY.trim() != UPSTREAM_UPDATE_KEY);
    }

}
