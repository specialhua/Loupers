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
}
strings! {
    folders => ("Folders","文件夹"),
    large => ("Large grid","大网格"),
    compact => ("Compact","紧凑"),
    filter => ("Filter","筛选"),
    rejected => ("Rejected","已拒绝"),
    clear => ("Clear filters","清除筛选"),
    reverse => ("Reverse","倒序"),
    filename => ("Filter filenames","筛选文件名"),
    editor => ("Editor","编辑器"),
    system => ("System default","系统默认"),
    open => ("Open selection   ↵","打开所选项   ↵"),
    stats => ("Stats","性能"),
    dismiss => ("Dismiss","关闭"),
    search => ("Search all roots","搜索所有目录"),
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
