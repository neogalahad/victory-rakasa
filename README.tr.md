# victory-rakasa

[cool_fox](https://github.com/DoubleGhosty/cool_fox) tabanlı, Windows/NVIDIA ve düşük bellekli sistemlere odaklanan deneysel fork. Kendi değişikliklerimizi upstream katkılarıyla birlikte, kaynak ve lisans bildirimlerini koruyarak yayımlıyoruz.

**Denediğimiz sistem:** RTX 2060 SUPER 8 GB VRAM, 16 GB RAM, Windows 11, oyun dosyaları SATA SSD üzerinde. Series S profili kullanılıyor.

## Gerçek durum

Prolog bitirildi ve açık dünyaya girildi. Son ölçülen koşuda açık dünyada yaklaşık 10 FPS görüldü; 40 sahne örneğinin medyanı 8,95 FPS. Önceki kapalı alanlarda shaderlar ısındıktan sonra kullanıcı 17–18 FPS gözlemledi; bu standart benchmark sonucu değil.

**30 FPS henüz sağlanmadı.** Renk/aydınlatma bozulmaları, su blokları, eksik shaderlar, doku yüklenme sorunları ve FPS düşüşleri devam ediyor. Son performans paketi 371 oyun dışı GPU testini geçti; oyun içinde henüz yeniden ölçülmedi. Uzun süreli stabilite garantisi yok.

**8 GB VRAM'e tamamen sığmış değiliz:** paylaşılan GPU belleği üzerinden sistem RAM'i kullanılmaya devam ediyor. 8 GB kartta dünyaya girebilmek ile bütün veriyi fiziksel VRAM'de tutmak aynı şey değil. Bir bilgisayardaki sonuç bütün 8 GB kartlara genellenemez.

## Kullanım

Derleme, DLSS kurulumu ve komutlar [ana README'de](README.md). Özet:

```powershell
$env:VICTORY_DLSS_SDK = 'D:\SDKs\DLSS'
cargo build --locked -p victory --profile dlss --features dlss
.\Run-Rakasa.ps1 -GameDirectory 'D:\Games\YourDump' -Upscaler DLSS `
  -DlssDirectory 'D:\SDKs\DLSS\lib\Windows_x86_64\rel'
```

NVIDIA SDK ve DLL ayrıca edinilir; repoya dahil değildir. Oyun dosyalarını kendi tam kopyanızdan sağlamanız gerekir. Cache, kayıt dosyası, oyun shaderı ve oyun görüntüsü dağıtılmıyor. Veriler varsayılan olarak `%LOCALAPPDATA%\victory-rakasa` altında tutulur.

[8 GB ayarları](docs/RAKASA-8GB.md), [ölçümler ve sınırlar](docs/RAKASA-PERFORMANCE.md), [değişiklikler ve katkı kaynakları](docs/RAKASA-CHANGES.md).
