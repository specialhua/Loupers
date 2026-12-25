use super::*;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum LangSetting {
    #[default]
    Auto,
    En,
    ZhHans,
}
#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum LabelSet {
    #[default]
    Lightroom,
    Bridge,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Lang {
    En,
    ZhHans,
}
impl App {
    pub fn lang(&self) -> Lang {
        match self.settings.language {
            LangSetting::Auto => {
                if loupers_platform::simplified_chinese() {
                    Lang::ZhHans
                } else {
                    Lang::En
                }
            }
            LangSetting::En => Lang::En,
            LangSetting::ZhHans => Lang::ZhHans,
        }
    }
}
macro_rules! strings{
 ($($key:ident => ($en:literal,$zh:literal),)*)=>{impl Lang{$(pub fn $key(self)->&'static str{match self{Self::En=>$en,Self::ZhHans=>$zh}})*}}
}
impl Lang {
    pub fn sort(self, mode: Sort) -> &'static str {
        let names = match self {
            Self::En => ["Name", "Capture", "Modified", "Rating", "Size"],
            Self::ZhHans => ["名称", "拍摄时间", "修改时间", "星级", "大小"],
        };
        names[match mode {
            Sort::Name => 0,
            Sort::Capture => 1,
            Sort::Modified => 2,
            Sort::Rating => 3,
            Sort::Size => 4,
        }]
    }
    pub fn colors(self) -> [&'static str; 5] {
        match self {
            Self::En => LABELS,
            Self::ZhHans => ["红", "黄", "绿", "蓝", "紫"],
        }
    }
    pub fn source_kind(self, kind: library::SourceKind) -> &'static str {
        match kind {
            library::SourceKind::Internal => self.src_internal(),
            library::SourceKind::External => self.src_external(),
            library::SourceKind::SdCard => self.src_sd(),
            library::SourceKind::Removable => self.src_removable(),
            library::SourceKind::Network => self.src_network(),
            library::SourceKind::Folder => self.src_folder(),
        }
    }
    pub fn source_kind_full(self, kind: library::SourceKind) -> &'static str {
        match kind {
            library::SourceKind::Removable => self.src_removable_full(),
            other => self.source_kind(other),
        }
    }
}
strings! {
    folders => ("Folders","文件夹"),
    large => ("Large grid","大网格"),
appearance => ("Appearance","外观"),
auto => ("Follow system","跟随系统"),
dark => ("Dark","深色"),
light => ("Light","浅色"),
sort_by => ("Sort by","排序方式"),
previous => ("Previous","上一项"),
next => ("Next","下一项"),
zoom => ("Toggle zoom","切换缩放"),
info => ("EXIF details","EXIF 详情"),
    filter => ("Filter","筛选"),
    rejected => ("Rejected","已拒绝"),
    clear => ("Clear filters","清除筛选"),
    reverse => ("Reverse","倒序"),
    filename => ("Filter filenames","筛选文件名"),
    editor => ("Editor","编辑器"),
    system => ("System default","系统默认"),
    open => ("Open selection   Return","打开所选项   Return"),
    stats => ("Stats","性能"),
    dismiss => ("Dismiss","关闭"),
    search => ("Search folders & files…","搜索文件夹与文件…"),
 sources=>("sources","个来源"),
 source=>("source","个来源"),
 fit_view=>("Fit","适应"),
 detail=>("Detail","细节"),
 path=>("Enter path…","输入路径…"),
    library => ("LIBRARY","图库"),
    addroot => ("+ Add","+ 添加"),
    folder => ("Folder path","文件夹路径"),
    add => ("Add","添加"),
    remove => ("Remove root from sidebar","从侧栏移除目录"),
    missing => ("Folder not found","找不到文件夹"),
    video => ("VIDEO  ·  Return to open","视频 · 回车打开"),
    empty => ("Add or select a folder to begin","请添加或选择文件夹"),
    none => ("No photos match","没有匹配的照片"),
    movie => ("VIDEO","视频"),
    edit => ("Open in editor","用编辑器打开"),
    approve => ("Approve","通过"),
    reject => ("Toggle rejected","切换拒绝"),
    stars => ("Clear stars","清除星级"),
    label => ("Clear label","清除色标"),
    trash => ("Move selection to Trash","将所选项移到废纸篓"),
    trash_all => ("Move all rejected to Trash","将全部拒绝项移到废纸篓"),
    undo => ("Undo last Trash","撤销上次移到废纸篓"),
    readonly => ("Read-only session","只读模式"),
    failed => ("Operation failed","操作失败"),
    trashed => ("Moved to Trash  ·  Cmd/Ctrl+Z to restore","已移到废纸篓 · Cmd/Ctrl+Z 恢复"),
    restored => ("Restored","已恢复"),
    settings => ("Settings","设置"),
    persist => ("Save rejects in XMP (-1)","拒绝写入 XMP (-1)"),
    selected => ("selected","已选"),
    star => ("stars","星"),
    undated => ("Undated","无日期"),
    grid => ("Grid","网格"),
    active => ("Active","解码中"),
    cancelled => ("Cancelled","已取消"),
    errors => ("Errors","错误"),
}

strings! {
    raw_preference => ("Default RAW preview", "默认 RAW 预览来源"),
    raw_this_photo => ("Load full-resolution RAW", "以全尺寸 RAW 加载"),
    raw_half_hint => ("Decode at half the width and height, about a quarter of the pixels.", "按约一半的宽、高解码，像素总数约为原图的四分之一。"),
    raw_choice => ("RAW preview source", "RAW 预览来源"),
    raw_auto => ("Auto", "自动"),
    raw_pair_first => ("Companion JPEG first", "配对 JPEG 优先"),
    raw_embedded_first => ("Embedded JPEG first", "内嵌 JPEG 优先"),
    raw_toggle => ("J · Companion JPEG / Half-size RAW", "J · 配对 JPEG / 半尺寸 RAW"),
    raw_fallback => ("Preferred source unavailable · using fallback", "首选来源不可用，已使用备用预览"),
    raw_title => ("Full-resolution RAW","全尺寸 RAW"),
    raw_cost => ("Estimated decode buffers. Decoding may take several seconds and use more memory. Confirm once per app session.","以上为解码缓冲区估算值。解码可能耗时数秒，实际内存占用会更高。确认后，本次运行期间不再提示。"),
    raw_decode => ("Decode","开始解码"),
    raw_loading => ("Decoding RAW · Esc to cancel","正在解码 RAW · Esc 取消"),
    raw_embedded => ("Embedded JPEG","内嵌 JPEG"),
    raw_pair => ("Companion JPEG","配对 JPEG"),
    raw_half => ("Half-size RAW","半尺寸 RAW"),
    raw_thumb => ("Thumbnail","缩略图"),
    cancel => ("Cancel","取消"),
    find => ("Bursts","连拍"),
    burst_columns => ("Columns","列数"),
    auto_columns => ("Auto","自动"),
    overview => ("Overview  G","分组总览  G"),
    compare_group => ("Compare  Enter","对比  Enter"),
    all_groups => ("All","全部"),
    unreviewed => ("Unreviewed","未审阅"),
    reviewed => ("Reviewed","已审阅"),
    starred => ("Starred","有星标"),
    all_rejected => ("All rejected","全部拒绝"),
    advance => ("Advance after keep","保留后自动下一组"),
    frame_number => ("Frame","帧"),
    burst_help => ("Hover to scrub   ·   Space to preview   ·   Enter to compare   ·   [ ] change groups","横移浏览组内照片   ·   空格预览   ·   回车对比   ·   [ ] 切换分组"),
    empty_filter => ("No matching groups","没有符合筛选条件的组"),
    groups => ("Groups","分组"),
    group => ("Group","组"),
    photos => ("photos","张照片"),
    similarity => ("Similarity","相似度"),
    review => ("Review  R","对比  R"),
    close => ("Close  Esc","关闭  Esc"),
    keep => ("Keep focused, reject others  K","保留焦点，拒绝其余  K"),
    sync => ("Sync zoom & pan","同步缩放与平移"),
    no_groups => ("No groups at this threshold","当前阈值下没有相似组"),
}

strings! {
    copy => ("Copy to…","复制到…"),
    rename => ("Rename…","重命名…"),
    primary => ("Primary","主目录"),
    backup => ("Backup (optional)","备份目录（可选）"),
    event => ("Event","活动"),
    year => ("Year","年"),
    month => ("Month","月"),
    day => ("Day","日"),
    joined => ("Joined date","合并日期"),
    camera => ("Camera folder","相机子目录"),
    verify_copy => ("Verify copies (CRC32)", "校验副本（CRC32）"),
    verify_hint => ("Reads each destination once more to compare with the bytes read from the card. This takes extra time.", "额外读回每份副本，与从卡中读到的数据比对，会增加复制时间。"),
    verifying => ("Verifying", "正在校验"),
    mismatch => ("CRC32 mismatch", "CRC32 校验不一致"),
    copy_unsupported => ("Copy operation unsupported", "不支持此复制操作"),
    dedupe => ("Add suffix on conflict (_1)","冲突时追加后缀 (_1)"),
    skip => ("Skip conflicts","跳过冲突"),
    prefix => ("Prefix / base","前缀或名称"),
    original => ("Original name","原名"),
    exif => ("Capture time","拍摄时间"),
    counter => ("Sequence","编号"),
    start => ("Start","起始"),
    width => ("Digits","位数"),
    approved => ("Approved (green)","已通过（绿色）"),
    accepted => ("Non-rejected","未拒绝"),
    apply => ("Apply","应用"),
    run => ("Start copy","开始复制"),
    conflicts => ("Name conflicts","名称冲突"),
    copied => ("Copied","已复制"),
    skipped => ("Skipped","已跳过"),
    renamed => ("Renamed","已重命名"),
    preview => ("Preview","预览"),
    custom => ("Custom","自定义"),
    busy => ("Reading metadata…","正在读取元数据…"),
    updating_xmp => ("Updating metadata…","正在写入元数据…"),
    saved => ("Saved","已保存"),
    failed_count => ("Failed","失败"),
    checking_names => ("Checking names…","正在预检文件名…"),
    renaming => ("Renaming…","正在重命名…"),
    cancelling => ("Cancelling…","正在取消…"),
    rolling_back => ("Rolling back…","正在回滚…"),
    rolled_back => ("Rolled back","已回滚"),
    rollback_failed => ("Rollback failed","回滚失败"),
    quick_look => ("Quick look  Space","空格快览  Space"),
    close_quick => ("Close  Space / Esc","关闭  Space / Esc"),
    src_internal => ("Built-in","内置"),
    src_external => ("External","外接"),
    src_sd => ("SD Card","SD 卡"),
    src_removable => ("Removable","可移除"),
    src_removable_full => ("Removable / Card","可移除 / 存储卡"),
    src_network => ("Network","网络"),
    src_folder => ("Folder","目录"),
    offline => ("Offline","离线"),
    online => ("Online","在线"),
    refresh_sources => ("Refresh sources","刷新来源"),
    source_label => ("Source","来源"),
    volume_label => ("Volume","卷名"),
    status_label => ("Status","状态"),
    offline_folder => ("Source is offline or unavailable","该来源离线或不可用"),
}
