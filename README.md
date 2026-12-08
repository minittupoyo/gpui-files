# gpui-files

Rust と [GPUI](https://www.gpui.rs/) 0.2.2 で作った、Windows 向けのファイルエクスプローラーです。
標準のエクスプローラーに近い操作感を目指しています。UI は日本語です。

![ダークテーマ](docs/screenshot-dark.png)

![ライトテーマ](docs/screenshot-light.png)

## 特徴

- 1タブ1ペイン。タブ（`Ctrl+T`）、フォルダーツリー（`Ctrl+Shift+E`）、ブックマーク、ドライブ一覧
- 詳細表示とコンパクト表示、列幅の変更、名前・サイズ・種類・更新日時での並べ替え
- 複数選択（Shift / Ctrl、ラバーバンド、ドラッグ中の自動スクロール）
- コピー・切り取り・貼り付け（バックグラウンド実行、進捗表示、名前の衝突時は置換／スキップ／両方残す）
- 削除はごみ箱へ。`Shift+Delete` で完全削除（確認あり）。`Ctrl+Z` で元に戻す
- 名前の変更、一括変更（`Ctrl+Shift+R`、検索=>置換）、新しいフォルダー
- ドラッグ＆ドロップ（フォルダー行・ツリー・タブへの移動、`Ctrl` でコピー、外部からのドロップ）
- 絞り込み（`Ctrl+F`）と、配下の再帰検索（`Ctrl+Shift+F`）
- システムのクリップボードと連携（エクスプローラーとのコピー＆貼り付け）
- フォルダーの変更を自動で反映
- ダーク／ライトテーマ（`Ctrl+Shift+T`）、日本語入力（IME）対応
- Nerd Font のアイコン、日本語対応フォント（HackGen35 Console NF）を同梱

## ビルドと実行

Windows と Rust（edition 2024 対応の stable）が必要です。

```powershell
cargo run --release
cargo run --release -- C:\path\to\folder   # 指定したフォルダーを開く（セッションは保存しない）
```

引数なしで起動すると、前回開いていたタブを復元します（`%APPDATA%` 配下に保存）。

## 主なキー

| 操作 | キー |
|---|---|
| 移動 | ↑ ↓ Home End PageUp PageDown |
| 開く / 戻る / 進む / 上へ | Enter / Backspace・Alt+← / Alt+→ / Alt+↑ |
| パス入力 | Ctrl+L または Alt+D |
| 更新 | F5 |
| 名前の変更 / 新しいフォルダー | F2 / Ctrl+Shift+N |
| コピー / 切り取り / 貼り付け | Ctrl+C / Ctrl+X / Ctrl+V |
| ごみ箱へ / 完全削除 | Delete / Shift+Delete |
| 元に戻す | Ctrl+Z |
| すべて選択 | Ctrl+A |
| 新規タブ / 閉じる / 切り替え | Ctrl+T / Ctrl+W / Ctrl+Tab |
| ブックマーク追加 / 一覧 | Ctrl+B / Ctrl+Shift+B |
| 隠しファイル | Ctrl+H |
| 表示切り替え | Ctrl+Shift+L |

下部のバーに主要なキーが表示されます。

### Vim 風キー

`GPUI_FILES_KEYMAP=vim` を設定するか、設定ファイル `settings.txt` に `keymap = vim` と書くと、
`j/k` 移動、`l` 開く、`h` 上へ、`c/x/p` コピー・切り取り・貼り付け、`d` 削除、`u` 元に戻す、`/` 絞り込みなどが使えます。

## 設定

`%APPDATA%` 配下の `settings.txt` に `キー = 値` の形式で書きます（テーマは `Ctrl+Shift+T` で切り替えると自動保存されます）。

| 設定 | 環境変数 | 値 |
|---|---|---|
| キーマップ | `GPUI_FILES_KEYMAP` | `explorer`（既定）/ `vim` |
| テーマ | `GPUI_FILES_THEME` | `dark`（既定）/ `light` |

## テスト

```powershell
cargo test
```

`tests/ui/` に、実際のウィンドウを操作する UI テストがあります。必ず `--sandbox <フォルダー>` 付きで起動する
ハーネス経由で実行してください。サンドボックスでは、指定フォルダーの外への変更、ファイルを開く操作、
ブックマーク・セッション・設定・システムクリップボードの書き込みが無効になります。

```powershell
cargo build
powershell -ExecutionPolicy Bypass -File tests\ui\scenario-phase0.ps1
```

## 制限事項

- ネイティブのコンテキストメニュー（シェル拡張）、シェルのアイコン、他アプリへのドラッグアウトには未対応です
- Windows 専用です（クリップボードとごみ箱の処理が Windows API に依存）

## ライセンス

本体は MIT ライセンスです(`LICENSE`)。同梱フォントは `assets/fonts/` にあり、それぞれ別のライセンスです。

- Symbols Nerd Font Mono: MIT(`NERD-FONTS-LICENSE.txt`)
- HackGen35 Console NF: SIL OFL 1.1(`HACKGEN-NOTICE.txt`)
