# rjtd 研究記録 0004: Document model and exports

Status: 実装記録。共同形式 RFC ではない

English source: [0004-document-model-export.md](0004-document-model-export.md)

## 実装の範囲

Document・DocumentCore・export API・診断 JSON は rjtd の契約。元記録の LF/段落対応と HTML 未実装は初期状態であり現行能力ではない。現在 HTML/PDF 経路は存在する。原本解析・model 所有と出力直列化を分離する。

[旧草案の扱い](https://github.com/OpenJTD/rjtd/blob/70c30fc295b10cd745fa9640d430afac4bebfc7b/openjtd-spec/rfc/0004-document-model-export.ja.md) に rjtd の旧 RFC 0004 を取り下げた経緯を記録している。
Rust type、candidate 条件、JSON、CLI、paint 近似、test、資源方針は実装動作であり、
native semantics の証明ではない。

`Document::plain_text`、`DocumentCore::plain_text`、WASM の `plainText()`、
TXT 出力はモデルの各段落の末尾に改行を 1 つ付ける。改ページ処理や Markdown 出力と
`Paragraph::visible_text_fragments` を共有し、ルビは親文字だけを 1 回出力する。
未知のオブジェクトは表示文字を補わずモデルに保持する。CLI の `cat` は原文ストリームを
直接読み、元の改行を保持する。

HTML は[観測した組](0003-document-text.ja.md)を `ruby` と `rt` で出力し、
親文字の下に置く形式には下側の配置を指定する。リンク付き脚注が 1 件の場合、
印と原本範囲がともに一致する表示文字列が現在の本文内に 1 つだけあれば、
その印から本文の後に置いたエスケープ済みの脚注へリンクする。
この読み順から印刷ページ、下部領域、区切り線は確定できない。
対応が確定しなかった脚注は原本の情報として保持する。

## 再現の入口

repository root で `cargo build --manifest-path rjtd/Cargo.toml -p rjtd-cli` を実行する。
解析・開示を許可された入力を使い、command の必須引数は `rjtd/target/debug/rjtd --help` を確認する。

```sh
rjtd/target/debug/rjtd export path/to/document.jtd --format json
rjtd/target/debug/rjtd document-info path/to/document.jtd
```

page number、stream、format などを要する command がある。結果には実際の全 command、
入力 ID/hash、作成 version、実装 commit、実行/skip、制限を記録する。private corpus の
検証を列挙しても public 再現性の証明にはならない。

## 過去の根拠

[分離前の完全な記録](https://github.com/OpenJTD/rjtd/blob/cce9cb20611c8c809a7376c8df6130aed14a0437/openjtd-spec/rfc/0004-document-model-export.ja.md) に raw example、command、local sweep、棄却仮説、実装履歴を
固定 commit で保持する。原本観測と実装動作が混在し、古い能力記述もある歴史資料であり、
現行形式の契約や実行可能な public fixture 一式ではない。共有 RFC 0001/0003 の import commit
と status は、この local 編集では変更しない。

## 分離作業

[解釈と描画の境界](../../../docs/ARCHITECTURE.ja.md) に沿い、混在関数を分ける。
本文、source span、unknown data、candidate、資源上限、出力動作を焦点を絞った回帰で保持する。
今回の文書変更で Rust module は移動していない。

## 保存した分離前の記録

以下は元の混合研究記録であり、能力・規定・仮説の記述には当時の状態が含まれる。上記の現在の範囲と区別する。

Status: draft

Observed: 2026-06-18

## Summary

`rjtd export` は現在、必要な layer boundary に従う。

```text
Document File
  -> Container
  -> DocumentParser
  -> Document Model
  -> Exporter
```

Exporter は raw JTD/JTT/JTTC bytes を直接読まない。

## Implemented Commands

```sh
cargo run -p rjtd-cli -- export ../rjtd-testdata/local-samples/a5.jtd --format json
cargo run -p rjtd-cli -- export ../rjtd-testdata/local-samples/a5.jtd --format md
cargo run -p rjtd-cli -- export ../rjtd-testdata/local-samples/a5.jtd --format text
cargo run -p rjtd-cli -- export ../rjtd-testdata/local-samples/setsuden_05.jttc --format json
```

`html` は planned format として認識されるが、未実装である。

## Initial Model Mapping

current model bridge は意図的に minimal である。

- extracted text は LF line endings に normalize される。
- non-empty lines は `Paragraph` blocks になる。
- each paragraph は one `TextRun` を含む。
- raw `/DocumentText` stream、inner `.jttc` `/DocumentText`、または embedded fragment payload は `Document` model に保存される。
- observed style/layout streams は record semantics が decode される前に named `UnknownStyle` model entries として保存される。
- style references は現在 `null`。
- unknown styles、objects、blocks は future preservation work のために model API の一部として残る。

この mapping は final JTD model ではない。project early stage で exporter boundary を実体化するために存在する。

## JSON Shape

initial JSON export は compact で model-oriented である。

```json
{
  "metadata": { "title": null },
  "blocks": [
    {
      "type": "paragraph",
      "style": null,
      "inlines": [
        { "type": "text", "text": "銀河鉄道の夜", "style": null }
      ]
    }
  ],
  "unknownStyles": [],
  "unknownObjects": [],
  "textCountRanges": [],
  "textControlBoundaries": [],
  "textBoundaryCandidates": [],
  "textParagraphBoundaryCandidates": [],
  "rawStreams": [
    { "name": "/DocumentText", "size": 240104 }
  ]
}
```

unknown payloads が model に存在する場合、JSON exporter が silently discard しないよう hex strings として出力する。

raw streams は JSON では name と size で要約される。bytes は later round-trip と structured parsing work のために in-memory model に保存される。

observed style/layout streams は現在 `unknownStyles` に stream path、raw payload、observed family、big-endian header fields、neutral record boundary candidates 付きで出力される。`a5.jtd` では次の style streams が保存される。

```text
/DocumentEditStyles
/DocumentViewStyles
/TextLayoutStyle
/PageLayoutStyle
/PageLayoutStyleHeader
```

app-core compatibility JSON も、これらを decoded paragraph styles として見せずに source として報告する。`getDocumentInfo` は `styleStreamCount`、`styleCandidateCount`、`styleCandidateNames`、`styleStreams`、`getStyleList` は `sourceStreamCount`、`getStyleDetail(0)` は `decoded:false` と `sourceStreams` を含む。

labeled `/TextLayoutStyle` records については、app-core style APIs が stable candidate IDs、observed names、`decoded:false`、source stream/offset/code metadata を持つ rhwp-shaped style candidates を expose する。これらの candidates はまだ paragraph や text-run style references ではない。

user が app-core `applyStyle` 経由でこれらの candidates を適用すると、rjtd は candidate ID を in-memory paragraph `StyleRef` として保存する。`getStyleAt` と model JSON はその fallback style reference を観測できる。これは editable model state であり、original JTD body/style streams を書き戻せることの証明ではない。

同じ observation data は CLI diagnostics からも利用できる。`rjtd style-records <file>` は preserved style stream families、header candidates、record layouts、offsets、codes、payload lengths、labels を出力する。`rjtd style-candidates <file>` は cross-sample correlation 用に labeled `/TextLayoutStyle` subset を stable per-document candidate rows として出力する。`rjtd text-layout-style-records <file>` は unlabeled records、payload lengths、digests、BE16 fields、short previews、labels、labeled records の candidate IDs を含む all `/TextLayoutStyle` records を出力する。`rjtd document-view-style-groups <file>` は `/DocumentViewStyles` group record payload lengths、digests、short previews を出力する。`rjtd text-position-style-context <file>` は `TCntV.01` tail fields と text/page style candidate IDs・record indexes・`/DocumentViewStyles` group records を比較し、`rjtd text-position-style-summary <file>` はこれらの hits を tail field ごとに aggregate し、`rjtd text-position-count-tail-field-roles <file>` は selected deltas で tail fields と adjacent field pairs を document-text unit/text hits と比較する。これらの hits は decoded model references ではなく evidence として扱う。

parsed `TextRun` values は source stream map から導ける場合に `/DocumentText` byte/UTF-16 source span を持つ。valid `TCntV.01` text-count entries は decoded-false `textCountRanges` として document model に保存される。JSON export と app-core `getDocumentInfo` は observed family、chosen start/end/span、declared start/end、tail fields、raw entry bytes、model text runs に対する byte/unit `documentTextOverlaps`、および `0x001c` や `0x000e` など observed delimiter candidates で分割した `/DocumentText` intervals に対する candidate `controlRangeOverlaps` を expose する。これらの overlaps は decoded-false top-level `textBoundaryCandidates` としても mirror され、application tools が recovered paragraph semantics と扱わずに possible paragraph-boundary evidence を inspect できる。nonzero-span、strict unit `0x001c`、dual-layout-exact subset は decoded-false `textParagraphBoundaryCandidates` として別に expose される。parser はまだこれらの ranges や candidates を paragraph styles、text-run styles、real paragraph boundaries、final layout geometry に attach しない。current 61 local samples では JSON export は全 samples で成功し、10 samples が non-empty `textCountRanges` を expose し、同じ 10 samples が少なくとも 1 件の `documentTextOverlaps` を expose し、`textParagraphBoundaryCandidates` は合計 10 rows を保存する。すべて `iwata_file` 由来である。

`/DocumentText` control boundary codes は decoded-false `textControlBoundaries` として別に保存される。named `/DocumentText` stream 由来の boundary では、JSON export と app-core `getDocumentInfo` が byte/UTF-16 unit source span も expose する。これらの boundary entries はまだ paragraph、line、style、object semantics には promote せず、後続の boundary/layout inference の evidence として保持する。

non-text visual/object stream evidence は decoded-false `objectStreamCandidates` として別に保存される。JSON export と app-core `getDocumentInfo` は candidate path、size、reason list、path-derived ownership candidate、image signature offsets、image payload spans、image payload object envelopes、SVG offsets、SO marker offsets、short payload prefix を expose する。model は complete detected image payload bytes を内部に保持し、JSON は payload metadata、undecoded header/trailer envelope metadata、conservative declared-length candidates、prefix numeric header fields、source-path candidates、short `payloadPrefixHex` preview を report する。`getValidationWarnings` はこれらを `JtdObjectStreamCandidateDiagnosticOnly` として report する。これらの entries は後続の image、shape、SVG、object、table recovery の evidence であり、まだ page paint operations や decoded Ichitaro object geometry ではない。

app-core navigation では、source-spanned text runs との隣接関係が安全に確認できる preserved `textControlBoundaries` を fallback paragraph character offsets に project できる。そのため `getControlTextPositions` は rhwp と同じ numeric-array return shape を保つ。nearest-control APIs は false table/picture/shape/equation/field/bookmark semantics を付けず、`type:"jtdControl"`、`decoded:false` diagnostics を返すことがある。

`getPageControlLayout` は同じ projection を page-scoped diagnostics に使う。fallback bounding boxes、`secIdx`、`paraIdx`、`controlIdx`、`charPos`、source、code、`decoded:false` を持つ control entries を返せるが、これは evidence-preserving placeholder であり decoded Ichitaro object geometry ではない。

app-core `getPageLayerTree` は fallback `pageBackground` paint op、fallback `textRun` paint ops、rhwp-shaped top-level `textSources` および per-op `source` spans を出力する。parsed `/DocumentText` spans が分かる場合、text entries は JTD byte/unit source ranges も含む。layer envelope は schema/resource table versions、output options、empty font resources、feature lists、fallback `textV2` diagnostics も含む。geometry はまだ rjtd の fallback text paginator によるもので、decoded Ichitaro page layout ではない。

旧形式の横書き罫線文書では、`/LineMark` が `0x0908` または `0x0909` の場合に限り、
1 ページに配置する候補を検討する。全行の対応と段の開始フラグが、ページ番号 0 の
`/PageMark` の範囲（1 段なら 1 区間、4 段なら連続する 2 区間）と一致する必要がある。
物理行の終端は `0x000e` とし、`0x0030` セル内の段落区切りでは行を進めない。
`0x008f` のグリッドを 1/4 em 単位と仮定した幅が収まり、行送りが既定の文字サイズと
整合する場合にのみ、現在のビューの `0x00f8` の余白を使う。対応しない改ページ、
本文との不一致、レコードの矛盾があればこの候補を棄却する。配置は近似値
（`decoded:false`）である。罫線を描画する際はグリッドの各区間をセルの範囲と
行の全幅に照らして確認する。塗りつぶしの意味は未確定である。

用紙番号 0 の連続する 2 区間には論理改ページを含む場合がある。4 段組みでは、
区切りの前後のセクション終端と再開、単独の `0x000c`、行フラグ `0x0082`、
第 3 段の開始が第 2 区間の境界と整合する場合に限る。用紙番号 1 の区間を
最初の用紙にまとめない。罫線行の外では単独の `0x0010` が物理行末に現れる。

### 旧形式の横書き文書の物理行

行の対応が完全な `0x0906`、`0x0908`、`0x0909` 形式では、ビュー、用紙、行、
ページの記録を表示本文全体と照合する。行フラグの最下位ビットと各ページ範囲の開始位置が
一致する必要がある。本文の末尾を 1 単位だけ超える終端値ではページを増やさない。
実際の空段落を含む範囲は末尾の白紙ページを生成し得る。見開きの 2 区間を
1 枚にまとめる場合は、同一用紙番号と区間境界の改ページも確認する。
オブジェクトのアンカーとルビの読みは本文行を増やさない。

負の差分で累積位置が -1 に戻る場合、汎用の読み取りはそこで停止する。
ページ配置では次の 2 通りに限って復元を試みる。

- リセット位置にページ範囲があり、次の差分がゼロで、残りがすべて段落区切りの場合。
- 同じ間隔で第 3 ページが始まり、区切り後の最初の 2 行が空でなく、本文末尾の
  終端値までの記録と次のリセットが一致する場合。裏付けのない末尾の記録から
  ページを作らない。

別の `0x0909` 形式の報告書には、259 バイトのビュー設定（`0x1001` のペイロード）と QLST 索引付きの
本文がある。リセットまでの保存済み部分を行、ページ、用紙の各記録と照合する。
残りの行は段落の寸法、セルの範囲、明示的な改ページに基づいて再配置する。
報告書 16 件の計 208 ページのうち、保存済みの行範囲に対応するのは 41 ページ分で、残りの
167 ページ分の境界は推定である。保存された論理ページ数と合わなければ配置案を
棄却する。ページ数だけでは欠けている改ページの位置は決まらない。

ここで確認するのは本文行の所属ページである。固定行送りの座標と文字サイズは
近似値であり、浮動枠やオブジェクトの配置には別の根拠が必要となる。

SVG と `getPageLayerTree` は表の配置判定を共有する。後続ページの本文を重複させる
グリッドは 1 ページ目の診断表示にとどめる。描画する `tableProjection` のセルには
`textSources` を参照する `sourceIds` を 1 件以上付けられる。原文の範囲と注釈を保持し、
同じ断片の代替 `textRun` は重ねて描画しない。描画するセルの外の断片は通常の本文に残す。
診断用グリッドは本文を抑止しない。

SVG ではストリーム名に含まれる XML 禁止文字を `\u{3}` などの読める表記にする。
モデルと JSON には元のコードポイントを保持する。

1 行のセルで推定文字送り幅が表示可能な幅を超える場合、SVG とレイヤーツリーは
全文を残して `textLength` と `lengthAdjust="spacingAndGlyphs"` を出力する。
この調整は描画用の推定であり、セル幅の解読を示すものではない。

PDF の横書きの通常テキストでは、半角カナに続く半角濁点・半濁点（U+FF9E、U+FF9F）
を同じベースライン上の新しいチャンクの先頭にする。計測と描画の両方でこの処理を行い、
PDF の文字マッピングで両方のコードポイントを保持する。アンカー指定、入れ子、縦書き、
幅指定のあるテキストはこの処理の対象外とする。

`getCanvasKitReplayPlan` は `default` と `compat` を受け付け、ページレイヤーの
背景と代替テキスト描画だけを報告する。`root/leaf/N` は `root.ops` の実際の添字を示し、
原文 ID は別に `textSources` を参照する。診断項目は原文 ID を持たずにパスを使う場合があり、
表のセルは代替描画を行わずに原文 ID を保持できる。表の描画やネイティブのテキスト枠は
代替テキストの直接再生項目に含めない。

current style stream summaries は neutral observation labels を意図的に使う。

- `family:"ssmg"` は `SsmgV.01` で始まる streams を表し、現時点では `TextLayoutStyle`、`PageLayoutStyle`、多くの `PageLayoutStyleHeader` payloads を含む。
- `family:"table"` は observed non-`SsmgV.01` style tables を表し、現時点では `DocumentEditStyles` と `DocumentViewStyles` を含む。
- `headerU32Be` と `headerU16Be` は final field names をまだ割り当てず、big-endian header candidates を expose する。
- `recordLayout:"ssmg-slots"` は `0x5555` または `0x4444` markers を持つ observed Ssmg slot records を、`offset`、numeric `code`、`codeHex`、`payloadLength`、存在する場合は conservative UTF-16BE `label` candidate で報告する。
- `recordLayout:"sequential"` は `u16 code + u16 payload_len + payload` に合う observed table records を報告する。`a5.jtd` では `/DocumentViewStyles` が現在 48 candidates を expose する。
- `recordLayout:"none"` は safe observed record boundary がまだ見つかっていないことを意味する。raw payload は引き続き保存される。

## Local Sample Result

`a5.jtd` では、blank lines を省くと JSON export は現在 490 paragraph blocks を生成する。

first block:

```text
銀河鉄道の夜				宮沢 賢治
```

table of contents は次のような recovered inline base text を含む。

```text
一、午后の授業
五、天気輪の柱
八、鳥を捕る人
九、ジョバンニの切符
```

観察済み `.jttc` template samples では、JSON export は `/JSCompDocument` を開き、inner CFB を decompress し、inner `/DocumentText` stream summary を保存する。

```json
{
  "blocks": [],
  "rawStreams": [
    { "name": "/DocumentText", "size": 564 }
  ]
}
```

これらの samples は extracted text が blank/control-heavy であるため、現在 zero non-empty paragraph blocks を生成する。

観察済み `cfb-embedded-document-text` samples では、JSON export は recovered source を `/EmbeddedDocumentText` として記録する。

```json
{
  "blocks": [
    { "type": "paragraph", "inlines": [{ "type": "text", "text": "参加者募集中団体名氏　名", "style": null }], "style": null }
  ],
  "rawStreams": [
    { "name": "/EmbeddedDocumentText", "size": 77380 }
  ]
}
```

この size は `ichitaro-20030706231249-success-001-success_data-fujimoto_file.jtd` 由来であり、他の embedded samples では異なる。

PDF regression coverage のため、`rjtd-export` には conditional local-sample smoke test がある。`rjtd-testdata/local-samples` が存在する場合、available `.jtd`、`.jtt`、`.jttc` samples をすべて parse し、各 document を PDF bytes に export したうえで PDF header、page marker、EOF marker、non-trivial size を確認する。これにより crate 内に redistributable fixtures がなくても sample-wide PDF export path を再現可能に保つ。

## Known Gaps

- Paragraphs は decoded JTD paragraph records ではなく extracted newlines から derive される。
- Style streams は raw named `UnknownStyle` data として保存されるが、style IDs は paragraphs や text runs にはまだ attach されていない。
- 観測した完全な組を `Inline::Ruby` として扱う。その他のルビや書式の意味は未解明。
- JTTC `JustCompressedDocument` support は observed single-member `-lh5-` profile に限定される。
- Embedded document text source boundaries は heuristic である。

## Next Steps

- `/DocumentText` の paragraph and inline record boundaries を decode する。
- preserved style streams を decode し、paragraphs と text runs に style references を attach する。
- 観測した組以外のルビや書式の制御を解明する。
- `.jttc` template/control-heavy `DocumentText` を blank paragraphs としてではなく model content として解釈する。
- embedded `/EmbeddedDocumentText` synthesis を proper object/stream ownership に置き換える。
- redistributable samples が利用可能になったら stable expected JSON fixtures を追加する。
