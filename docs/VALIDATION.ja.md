# rjtd 検証記録

ローカルで実施した検証の範囲と限界を記録する。
[機能状況](FEATURE-STATUS.ja.md)、[roadmap](ROADMAP.ja.md)、[fixture guide](../rjtd-testdata/README.ja.md) を参照する。

## PDF のページ本文とレイアウト抽出 (2026-12-27)

ネイティブ PDF 出力では各ページの描画命令をそのページのコンテンツストリームに置き、
対応するリソースをページに設定する。従来の座標変換とクリッピング矩形を明示し、
文字は一度だけ描画する。入れ子の Form XObject には `/FormType 1` を残す。
大きなコンテンツストリームには、サイズを削減できる場合に LZW 圧縮を使う。

初回は手元の対照文書 65 件と、表の後に本文が続く例や脚注を含む合成入力 21 件を比較した。
全 115 ページで pypdf 6.14.2 と PyMuPDF 1.28.0 の通常の抽出結果は空白や改行も含めて
変更前と一致した。PyMuPDF の単語座標、PyMuPDF の 1 倍・2 倍と macOS PDFKit の
1 倍の描画ピクセルも一致した。合計サイズは 1,330,353 バイトから 1,596,338 バイトに増えた。

pypdf の `page.extract_text(extraction_mode="layout")` は従来、文字のある 112 ページ
すべてで空の結果を返していた。変更後は 112 ページすべてから文字を抽出できた。
NFKC 正規化後に空白を除いて通常の抽出と比較すると、99 ページで文字と順序が一致し、
11 ページで順序だけが異なった。縦書きの 2 ページでは回転した文字が計 92 文字除外された。
`layout_mode_strip_rotated=False` を指定すると、この 2 ページでも文字ごとの出現数は
一致したが、順序の差は残った。図形のみの 3 ページは引き続き空だった。
この比較で文書の意味上の読み順までは判定していない。

### 縦書き、上付き文字、長い脚注

ページのコンテンツストリームを変更した時点を基準に、同じ 115 ページを再検証した。
5 ページに変化があった。残り 110 ページでは PyMuPDF の 1 倍・2 倍と macOS PDFKit の
1 倍の描画ピクセルが一致した。

- 縦書き 2 件とも pypdf と PyMuPDF の通常の抽出では、正規化後の 166 文字を原文の
  順に保持した。小書きの仮名と句読点 `、。` を正立させ、標準のレイアウト抽出で
  得られる文字数は 118・122 文字から 133・137 文字に増えた。括弧や長音記号など、
  回転した文字は引き続き除外される。PDFKit では文字ごとの出現数は同じだが抽出順が変わった。
  2 件目では `cat` が原文の改行を保ち、確認済みの縦中横の数字 2 組を復元した。
- 対照文書の印刷結果で 10.44 pt の文字が約 4.80 pt 上がることから、明示的な上付き文字の
  移動量を 0.46 em と推定した。書式が混在する例ではレイアウト抽出の 42 文字すべてと
  その順序が参照 PDF と一致した。脚注の参照記号は従来どおり 0.5 em 上げる。
- 幅の広い英字 50 文字と 60 文字の脚注はそれぞれ 2 行に収まった。区切線と脚注全体が
  本文と重ならない場合だけ配置する。リンク済みの脚注を配置できない場合は CLI が警告する。

文字のある 112 ページのうち、NFKC 正規化と空白除去後に通常の抽出とレイアウト抽出が
一致したのは 100 ページで、10 ページは順序のみが異なった。縦書き 2 ページでは回転した
文字が計 62 文字除外された。回転した文字も含めると全文字が残り、順序の差は残った。

## 索引付き本文の改ページと行をまたぐルビ (2026-12-27)

[#34](https://github.com/OpenJTD/rjtd/issues/34) と
[#35](https://github.com/OpenJTD/rjtd/issues/35) で報告された原本は入手できていない。
以下は独自に用意した資料での検証である。保存された行を使う条件は
[研究記録 0003](../rjtd/docs/research/0003-document-text.ja.md) を参照。

| 検査 | 結果 | 限界 |
| --- | --- | --- |
| UTF-16 で 60,000 単位を 3 分割した合成文書。最終段落以外は 127 字と改行で構成し、1 行 40 字、1 ページ 40 行に設定 | 両版とも抽出本文は完全に一致。0.0.3 の PDF は 35 字で折り返して 62 ページとなった。修正後の PDF は 47 ページの全 1,875 行が期待値と一致した。 | 期待値は合成時に設定した区切りから算出。同じ長さで改行のない 40 字詰めの対照文書は 1,500 行、38 ページとなった。 |
| 手元の 90 段落の文書。本文と保存された行・ページ情報を保ち、本文を QLST の 3 部分に再配置 | 5 ページから 3 ページになった。一太郎と修正後の PDF はどちらも各ページが 40、40、10 行だった。 | 一太郎の PDF と各行の本文を比較する際は空白を除いた。修正後のベースラインは 1.2〜1.4 pt 低かった。 |
| [公開ルビ資料 3 組](https://github.com/OpenJTD/corpus/tree/main/samples/native) を QLST に再配置 | 一太郎の PDF と本文の改行位置、読みを表示する行が一致。別の 10.5 pt の合成例では 1 行に「よみがなを」、または連続する 2 行に「よみ」「がなを」をそれぞれ一度だけ表示した。 | 一太郎の資料では親文字が分かれない。読みの分割位置は推定である。 |
| 変更していない手元の JTD 63 件、JTT 1 件、JTTC 1 件 | 抽出本文とページ数は 0.0.3 と一致。全 65 件で一太郎の PDF とページ数が一致した。 | 個々の字形や画像はこの検査の対象外。 |

## 実装の検証 (2026-10-18)

対象は `ca4bdf38faca902df3632e33518cb07049c57914` と未 commit の portable 解釈、
原本 CFB 保持、限定 source patch、堅牢化の変更である。Live checkout の iCloud 読取が
停止したため physical source copy で検証し、最終 code/API/script 15 ファイルの hash を
checkout と照合した。Local 開発結果であり、新しい remote CI や release ではない。
詳細 report と native 入力は ignored private storage に保持する。

| 検査 | 最新結果 | 根拠の境界 |
| --- | --- | --- |
| Core unit test | 106 passed、private 入力 2 ignored | Ignored assertion は未実行 |
| Source-only model / resource-limit integration | 31 / 17 passed | Renderer 初期化不要 |
| Default-feature source patch | 3 passed | 同じ profile の別 build 構成。独立 case として加算しない |
| Portable 解釈 / report tool 回帰 | 6 / 9 passed | Synthetic 契約と local 再現。独立した形式承認ではない |
| Private native 本文 / baseline JSON | 4 完全一致 / 4 byte-identical export | 一つの native version、二つの本文。視覚比較なし |
| 原本 archive | input/inner CFB 5 個、stream snapshot 62 個が完全一致 | 原本保持であり編集結果の保存ではない |
| 限定 source-patch candidate | 3 個を reparse、各 file 1 byte 変更、他の 40 stream 不変 | JTTC patch は拒否。実際の native reopen/save/reopen は未検証 |
| 決定的な不正入力 smoke | 4 seed、1,048 case、生成 CFB の再現一致 | Failure/timeout なし。Coverage-guided fuzzing ではない |
| 公開前 quality gate | Full workspace format/check/test、all-target Clippy、source-only test、portable 検証、Python report 回帰を通過 | Public checkout に private native 入力はない。Native fidelity の証明ではない |

公開前検証は `ed0a8ce` を基準とする別 checkout で、確認済み公開 47 ファイルだけを
反映し private native 入力なしで再実行した。Full workspace は 547 passed、31 ignored、
source-only model test も通過した。Local sample 不在で早期 return する test は private
入力検証の根拠としない。最初の full build は一時 disk 容量不足で停止したため、incremental
compile を無効にして成功するまで再実行した。停止した試行を成功件数に含めない。

以下は各日付の範囲と件数を保持する。以前の 786-case smoke や少ない unit test 件数は
当時の段階であり最新の合計ではない。67 対・85 page は別の 2026-10-07 描画監査であり、
新規本文 4 入力によってその視覚検証件数を増やさない。現在の能力は [機能状況](FEATURE-STATUS.ja.md)、
未完の native gate は [source-patch profile](../rjtd/docs/research/source-text-patching.ja.md) で管理する。

## 入力と revision

2026-10-07 の local native batch は原本/PDF 67 対・85 page、checklist 69 項目中 T04/O07 は保留である。
原本と詳細出力は private のままで public corpus へ移していない。実装監査は checkout `3869c48`、
同一 engine source の dev `cce9cb2` を対象にした。当時の文書整理は新実装・releaseではない。後続の整理検証は下記に別記する。

67 ケースの SVG/layer は既に調査した artifact と同一性を確認した。PDF 本文・page 寸法/数、限定 geometry/paint、
source span、対象 source-profile 回帰は各検証範囲で比較した。bold、plain fixed pitch、cell padding は修正後 artifact を
使う。抽出順と文字欠落を区別し、printer tile/primitive 数を model object 数と同一視しない。

## 結果の範囲

当該入力集合で source 根拠を確立した作業は実装・検証済みで dev にある。全 glyph 位置、一般 editing、任意 version、
全形式意味の証明ではない。[CI 37505779347](https://github.com/OpenJTD/rjtd/actions/runs/37505779347) は
`cce9cb2` の quality/MSRV を通過し、508 passed・0 failed・31 ignored を記録した。
未 commit 文書の CI 結果や private assertion の実行証明ではない。

## 既知の差異

| 範囲 | 検証/保持した情報 | 残る限界 |
| --- | --- | --- |
| P09 note/ruby | 本文とリンク、マーカー範囲、限定的な書式。単純な横書きの1ページで、対応する脚注1件を下部に区切線付きで折り返して代替表示 | 印刷位置・文末指定・間隔・ベースラインは未解読。複数ページの文書や、本文と重なる脚注は配置しない。 |
| 日本語 plain flow | 原本行/余白/indent/font/fixed pitch | 一般字間と wrapped-line 分散未解決 |
| bookmark | 名前と元 directory/position bytes | address 単位/normalization/navigation 未解読。固定 +29 は反証あり |
| O01/O02 image | image/frame 寸法、mode、clearance | inline baseline と代替 font wrap split に差異 |
| 一般描画 | 限定 source profile と根拠保持 | 正確な native font/printer と任意 variant は未証明 |
| 編集 | 基本本文操作と facade | 原本保持 mutation/save/reopen・一般再生成は未完成 |

旧形式を含むローカルの JTD と参照 PDF 22 組について、再出力した全 39 ページの
ページ数と MediaBox（各辺の許容差 1 pt）を確認した。対応を確認できない
`46.pdf` は対象外。文字配置、罫線、画像の一致を示す検査ではない。

このうち 7 組では、記録された行を使う描画処理で埋め込み画像 37 点が SVG と
レイヤーツリーの両方で対応するページに現れることを確認した。2 段組に配置した
単一フレーム GIF 11 点を含む。フレーム参照の一意性、寸法の一致、画像データの
範囲を照合した。位置、回り込み、描画順は候補のままで、ベクター図形とクラス名の
ないオブジェクトは検査対象外。

現行版対照は歴史的実文書の pagination/orientation 反例を解決しない。規則/version ごとに適用を検証する。
独立 contrast の不足は field 役割の証明を制限するが、形式に機能がないという証明ではない。

## 再現と報告

[fixture tier](../rjtd-testdata/README.ja.md#verification-tiers) に従い、入力識別/権利、version、command、revision、
実行/skip、差異を記録する。synthetic parser 契約、import 経路、native 出力比較を区別する。
詳細 local audit は ignored workspace にあり、public checkout に含まれると主張しない。
品質 workflow の範囲と忠実度/browser runtime の検証を分ける。今回の文書整理で新 native 入力を作成していない。

## 解釈/描画整理の検証 (2026-10-08)

model の optional `rendering` 境界は上記67対の形式監査と別に検証する。local workspace
回帰は `local_` 除外で483 passed/0 failed/17 ignored/52 filtered、source-only は43 passed、
bitmap なしの描画は228 passed/11 ignored/24 filtered。両 Clippy、workspace/source-only MSRV、
WASM、format、警告なし doc を通過した。stream/record/image 予算は描画なしでも検証し、
app page 予算は描画構成で保持する。

独立 consumer で source query、`DocumentCore` と bitmap 依存の不在、bitmap なし描画、
default 描画を確認した。private native31ケースの model 調査は renderer 有無で同一だった。
default 出力比較は31ケース49 pageの整理前rjtd出力が基準で、原本officeとの完全一致ではない。
日付境界をまたぐ PDF 比較では既存 exporter API で printing date を固定する。

model/parser、資源予算、app state、snapshot、移動した調整処理の本体を照合した。
外部依存、共同 repository 変更、Windows 入力は追加していない。候補の限定profileと
raw/unknownを維持する。WASM名称/APIと後続release preflightは別作業として残る。

## WASM 名称と互換 API review (2026-10-08)

Rust/viewer の基本名は `JtdDocument`。Rust `HwpDocument` alias と生成 JS `HwpDocument`
を維持し、`rjtd.mjs` は同じ constructor を両名で公開する。既存明示 export266名と
転送本体は同一であり、viewer 未使用だけを理由に公開 SDK method を削除しなかった。

生成 WASM runtime で alias identity、viewer7呼出し、入力/date error、未対応export契約が
通過した。既存 native JTD/JTT/JTTC7ケースで生成と全page描画を実行した。workspaceは
485 passed/0 failed/17 ignored/52 filtered。Clippy/MSRV/WASM/doc/package/noticesも通過し、
CIに生成SDK実行検証を追加した。全browser sessionやediting/round-trip証明ではない。
後続release preflightは別作業として残る。

## 整理完了の監査 (2026-10-08)

承認済み local 整理は source/render/app 所有、独立 source model build、JTD wrapper 名称/互換review、
version-aware release preflight を対象とする。形式研究とediting忠実度は [TODO](../TODO.ja.md) に残す。
共同policy/schema repositoryとWindows入力作成は変更していない。

最終境界監査で JSON style framing がexporterで解読されている点を発見した。
`UnknownStyle.record_summary()` が原本queryを担当し、exporterはmodel結果と保持根拠だけを直列化する。
exporterからcontainer/stream/record parserを呼ばない。既存native31ケースのJSONはbyte同一。
parser/model/資源予算/移動調整本体を照合し、package versionとCargo.lock依存versionは不変である。

preflightはtarget/internaldependencyの実versionを読み、既公開versionを拒否し、credentialなし/locked/
dry-run-only/testkit境界を保持する。offline16ケースと [CI37651063553](https://github.com/OpenJTD/rjtd/actions/runs/37651063553)
が `89a5b9b` で通過した。生成SDK検証の [CI37648063000](https://github.com/OpenJTD/rjtd/actions/runs/37648063000)
は `265239c` で通過した。package公開/tag移動/owner変更/hosted deployは行っていない。

境界は既存model crate内module/featureであり、公開互換stubはediting対応を意味しない。
P09 note領域/separator、Japanese tracking、bookmark正規化、inline baseline、一般round-tripは未確定。
上記native回帰は整理前rjtd出力保持であり原本office完全一致の証明ではない。

## Portable 解釈と制限付き mutation 検証 (2026-10-18)

[最小検証](../rjtd-testdata/INTERPRETATION.ja.md) は既存 style/query 三件と新しい portable
text/range/保持原本三件、計六つの source-only assertion を選ぶ。自作論理 stream 二つの
recipe と SHA256 を記録し、CFB wrapper も合成と明記する。native 作成の証明ではない。

`ca4bdf38` と 2026-10-18 の作業変更で六件が通過し、private 入力と別 corpus のない source
snapshot でも再現した。export source ID と test/input hash を report に残した。
これは local 再現であり他 maintainer の独立確認ではない。reporting 回帰九件も通過し、古い成功 report の置換、
test 欠落/ignore、部分成功後の process failure、path escape、native 入力の欠落/hash 不一致、
imported 入力、text/改行不一致を検証した。native manifest 未指定のため native tier は明示的に skip した。

default 描画 feature なしで追加 dependency のない `fuzz_interpretation` を build した。
合成 seed 三つについて固定境界入力各六件と mutation 各256件、合計786件を seed 20261018
で実行し、assertion/process failure と入力ごとの二秒 timeout はなかった。
input 128 KiB、累積展開/stream 256 KiB と record/image 上限を適用した。
coverage-guided fuzzing や網羅的 robustness/security の証明ではない。

format、source-only all-target Clippy、package 内 fixture 収録確認も通過した。
CI workflow に実行を追加したが、この local 作業では新 remote CI、package 公開、deploy は行っていない。
この時点の保持 assertion は選択 stream と未知補助バイトを対象とした。
後述の原本 CFB 保持検証で、解釈とは別に保持範囲を拡張した。

## 新しい private native text 最小検証 (2026-10-18)

一太郎 2026 体験版 0.3.3611 で直接作成した四ファイルを、対象ファイルの明示的な転送許可後に
local private 研究用として検証した。二つの作成本文を対象とし、段落文書の JTD/JTT/JTTC と
別の空白/改行 JTD である。四つの独立作成 version や新 public corpus ではない。

転送後の原本サイズ/SHA256 は全て一致した。現 source の CLI 出力は Windows の原入力から
独立計算した UTF-8 hash と完全一致し、段落三形式は各199 bytes、空白例は73 bytes、LF と
末尾改行なしである。空白正規化や期待 hash の変更は行っていない。portable/native 両 tier を
必須とした report で portable 六件と native text 四件が通過し、四ファイルとも renderer
なしの制限付き source-only model target で解析できた。

既存 CLI artifact は iCloud の `dataless` placeholder だったため、物理的な一時
`CARGO_TARGET_DIR` で再 build してから最終検証した。停止した cache build は成功件数に含めない。
入力/provenance/期待 hash/詳細 report は ignored private 領域に保持し、内部作成者 metadata と
再配布権限は未検証である。原本/PDF は tracked fixture に追加していない。PDF/脚注対照は
比較しておらず、任意 version、視覚忠実度、編集、round trip の証明ではない。

## 原本 CFB 保持 (2026-10-18)

model は入力 CFB 全バイトと展開済み `/JSCompDocument` 内部 CFB を不変の共有原本として
保持する。未知 stream、空 storage、生の directory 関係/metadata、未使用 sector、padding、
末尾バイトも含む。既存の選択的な解釈用 `raw_streams` と出力は別に維持する。
論理 stream 回復は物理 directory ID、明示的な payload allocation 上限、不完全 chain 状態を使う。

container test 14件が通過し、重複名/名前なし/到達不能 entry、mini/regular/空 stream、
cycle/切断/範囲外 chain、巨大宣言 size、回復上限境界を含む。source-only model unit test
26件が通過し、外部/内部の未知 stream 分離と共有資源予算を確認した。default model archive
test 3件も通過し、本文編集と snapshot 復元で不変の原本バイトを共有した。変更 Rust file の
format と core/model source-only all-target Clippy が通過した。全 tree の format 走査は
iCloud file 読み出しで停止したため終了し、workspace 全体の成功とは数えない。

上記 private native 四ファイルは外部/内部の五 container 全バイトを保持した。論理 stream
snapshot 62件は全て complete で、既存 path reader のバイトと一致した。更新した bounded
mutation target は原本保持と directory ID 読み出しも検証し、決定的786件は assertion failure
と入力ごとの timeout なしで通過した。

実 checkout の CLI 再 build と revision 調査は iCloud 読み出しで止まったため、残る検証には
変更した実装/API 十ファイルの hash を記録した物理 source copy を使用した。portable 六件と
独立期待値による native text 四件が通過し、JSON 四件は変更前とバイト単位で一致した。
中断した実 checkout の試行は成功に数えず、最終 CLI 回帰は記録した source copy の結果とする。

入力 archive は `max_input_bytes` 内で入力サイズ分を一度追加確保し、内部 CFB は再展開/コピー
なしで移す。clone は原本を共有する。遅延 CFB 調査には per-read payload 上限以外の parsing
overhead がある。全バイト保持は任意に壊れた論理 stream の完全回復、未知 field の意味、
model 編集の符号化、一太郎での構造保持 save/reopen を証明しない。

## 限定原本 patch と CFB 強化 (2026-10-18)

実験的 [source patch profile](../rjtd/docs/research/source-text-patching.ja.md) は単一の原本 plain
text event 内で同長 ASCII 英数字を置換する。mini/regular sector を直接対応付け、CFB allocation/
metadata を再構築しない。古い期待値、無効 span、共有 allocation、壊れた chain、長さ変更、圧縮
原本を拒否する。候補準備 API であり fallback app 編集の直列化や native Save の証明ではない。

CFB inventory は path を反復処理し、path 確保総量を入力の八倍に制限して model に伝播する。
20,000 sibling、過大な nested path、算術 overflow を回帰に含める。free/FAT/DIFAT 終端を
complete と報告しない。
lenient DIFAT は過大な宣言 count でも訪問済み sector で止まり、FAT table 展開前に
FAT sector inventory の重複を拒否する。
無効な sector geometry を先に拒否し、32-bit の mini-sector offset overflow も防ぐ。
patch は通常 reader の寛容な metadata 修復でなく依存 library の strict mode を明示する。

core unit test は106件通過、private 入力二件は ignore。source-only model は31件、資源上限回帰は17件通過し、
source patch 三件は default 描画構成でも通過した。core/model source-only all-target Clippy が
通過した。regular text/未知 stream CFB を含む合成 seed 四つで固定境界/mutation 1,048件が通過し、
生成 CFB の再生成バイト一致も必須とした。seed から storage 作成 timestamp を除く。
coverage-guided fuzzing や網羅的 memory/security の証明ではない。

既存 private JTD/JTT 三入力で各一ファイルバイトだけ変わる再解析可能な候補を作成した。
合計40の他 stream と directory は同一で、原本 archive も不変だった。JTTC patch は拒否した。
portable 六件と独立期待値による native text baseline 四件も通過し、baseline JSON 四件もバイト一致した。実 checkout の iCloud
読み出し停止を避け物理 source copy を使用し、変更 source hash を local report に記録した。

一太郎での open/save/reopen は未検証。原本/候補 hash、一バイト recipe、独立期待 text
hash を private に用意し、既存 native 原本で次の検証を行えるようにした。
新 native 作成根拠、native round trip、package 公開、deploy の成功は主張しない。
