# 10 内容 XML 的 schema 全表（2026-12，由反编译产物抽取）

## 0. 为什么这份能出来，而不需要真实课件样本

`07-证据与索引.md` 把「内容 XML 的 schema」列为最后一条未确定，理由是**需要真实课件样本**。
**不必** —— 存储层的契约类在反编译产物里是**源码形态**，而且标注带**中文描述**：

```csharp
[SaveInfoContract("Board")]
public class BoardSaveInfo : SaveInfo
{
    [SaveInfoMember("SlideWidth", IsRequired = false, Description = "画板宽度")]
    public double SlideWidth { get; set; }
    ...
}
```

`[SaveInfoContract("X")]` 给出 **XML 节点名**，`[SaveInfoMember("Y", IsRequired, Description)]`
给出**子节点名、是否必需、以及一句中文说明**。抽取脚本：`tools/extract_schema.py`。

## 1. `.enbx` 的骨架（从这 135 个契约里挑出顶层）

| XML 节点 | 契约类 | 关键成员 |
| --- | --- | --- |
| **`Document`** | `CompoundDocumentSaveInfo` | `Name` · `Creator` · `LastModifiedBy` · `CreatedDateTime` · `ModifiedDateTime` · `CreatedDocumentVersion` · **`DocumentVersion`（必需）** · `CreatedAppVersion` · `AppVersion` |
| **`Board`** | `BoardSaveInfo` | `SlideWidth`（画板宽度）· `SlideHeight`（画板高度）· **`Slides`（= `SlideIds`，必需）** |
| **`Reference`** | `ReferenceSaveInfo` | `Relationships`（必需） |
| **`Relationship`** | `RelationshipSaveInfo` | `Id`（必需）· `Target`（必需）· `Hash`（= `HashCode`） |

**这与 `05` §2.1 的结论对上了**：容器是 ZIP + OPC、内容是 XML、合法性判定看
`VersionPath`（`Document.xml`）、版本号取 `DocumentVersion` —— **而 `DocumentVersion`
在这里标注为「必需」**，两处独立吻合。

## 2. 全部契约类

下面是 `tools/extract_schema.py` 的完整输出（135 个契约类）。
**每行的括号里是 C# 属性名**（两者不同时说明 XML 名与代码名不一致），
后面是必要性与中文描述。

```
抽到 135 个契约类

=== BoardSaveInfo  →  XML 节点 "Board"  (3 个成员) ===
   SlideWidth (SlideWidth)                 画板宽度
   SlideHeight (SlideHeight)               画板高度
   Slides (SlideIds)                  必需   页面Id集合

=== PlaceholderMap  →  XML 节点 "PlaceholderMap"  (2 个成员) ===
   Id (Id)                                 
   Type (Type)                             

=== HardPenInkSaveInfo  →  XML 节点 "Ink"  (2 个成员) ===
   StylusTipTransform (StylusTipTransform)      
   FitToCurve (FitToCurve)                 

=== LineSaveInfo  →  XML 节点 "Line"  (2 个成员) ===
   HeadEnd (HeadEnd)                       箭头前端
   TailEnd (TailEnd)                       箭头末端

=== ArrowSaveInfo  →  XML 节点 "Arrow"  (4 个成员) ===
   Type (Type)                             箭头类型
   ArrowType (ArrowType)                   箭头类型
   Width (Width)                           线端宽度
   Length (Length)                         线端长度

=== PenSettingSaveInfo  →  XML 节点 "PenSetting"  (4 个成员) ===
   LineCap (LineCap)                       线段末端的形状
   LineJoin (LineJoin)                     连接两条线或线段的形状
   DashStyle (DashStyle)                   边框虚线类型
   IsArrowDash (IsArrowDash)               箭头是否虚线

=== SlideAnimationExtensionSaveInfo  →  XML 节点 "SlideAnimationExtension"  (1 个成员) ===
   TransitionMediaSource (TransitionMediaSource)      幻灯片动画切换音频文件资源

=== CompoundDocumentSaveInfo  →  XML 节点 "Document"  (9 个成员) ===
   Name (Name)                             
   Creator (Creator)                       
   LastModifiedBy (LastModifiedBy)         
   CreatedDateTime (CreatedDateTime)       
   ModifiedDateTime (ModifiedDateTime)      
   CreatedDocumentVersion (CreatedDocumentVersion)      
   DocumentVersion (DocumentVersion)  必需   
   CreatedAppVersion (CreatedAppVersion)      
   AppVersion (AppVersion)                 

=== MetadataSaveInfo  →  XML 节点 "MetadataContract"  (4 个成员) ===
   SaveInfoName (Name)                     
   SaveInfoFriendlyName (FriendlyName)      
   SaveInfoType (Type)                     
   FallbackSaveInfo (FallbackType)         

=== ReferenceSaveInfo  →  XML 节点 "Reference"  (1 个成员) ===
   Relationships (Relationships)      必需   

=== RelationshipSaveInfo  →  XML 节点 "Relationship"  (3 个成员) ===
   Id (Id)                            必需   
   Target (Target)                    必需   
   Hash (HashCode)                         

=== CloneItemSaveInfo  →  XML 节点 "TypeCloneItem"  (1 个成员) ===
   Item (Item)                             

=== AesFileContentParserSaveInfo  →  XML 节点 "AesFileContentParser"  (1 个成员) ===
   Key (Key)                               

=== AdvancedSaveInfoMetadata  →  XML 节点 "SaveInfoMetadata"  (3 个成员) ===
   SupportsFallback (SupportsFallback)      
   ImportanceLevel (ImportanceLevel)       
   NodeName (NodeName)                     

=== ErCiFuncSaveInfo  →  XML 节点 "ErCiFuncSaveInfo"  (3 个成员) ===
   FactorA (FactorA)                       二次函数a
   FactorB (FactorB)                       二次函数b
   FactorC (FactorC)                       二次函数c

=== FuncMeshSaveInfo  →  XML 节点 "FuncMeshSaveInfo"  (7 个成员) ===
   YGraduation (YGraduation)               网格的Y轴刻度的步长
   XGraduation (XGraduation)               网格的X轴刻度的步长
   GraduationTagStep (GraduationTagStep)      网格的刻度标记的步长
   GraduationTagValueStep (GraduationTagValueStep)      网格的刻度标记值的步长
   GraduationTagScale (GraduationTagScale)      网格刻度标记缩放倍数
   BasicSize (BasicSize)                   单个单元格大小
   ShowTypes (ShowTypes)                   显示方式

=== FuncSaveInfo  →  XML 节点 "FuncSaveInfo"  (4 个成员) ===
   FunctionType (FunctionType)             函数类型
   FunctionString (FunctionString)         函数字符串
   FuncBrush (FuncBrush)                   函数、表达式颜色
   ID (ID)                                 函数ID

=== FuncViewerSaveInfo  →  XML 节点 "FuncViewerSaveInfo"  (3 个成员) ===
   FuncMeshSaveInfo (FuncMeshSaveInfo)      函数网格SaveInfo
   VisualBounds (VisualBounds)             可视区域Bounds
   FunctionCollection (FunctionCollection)      函数SaveInfo集合

=== YiCiFuncSaveInfo  →  XML 节点 "YiCiFuncSaveInfo"  (2 个成员) ===
   FactorA (FactorA)                       一次函数a
   FactorB (FactorB)                       一次函数b

=== LineSaveInfo  →  XML 节点 "LineProperty"  (2 个成员) ===
   StartOffset (StartOffset)               相对于段落的行起始偏移量
   Length (Length)                         行包括的字符数量

=== ParagraphSaveInfo  →  XML 节点 "TextLine"  (13 个成员) ===
   LineSpacing (LineSpacing)               行高，倍数行距
   FixedLineSpacing (FixedLineSpacing)      固定值行高(单位px)
   TextRuns (TextRuns)                     字符列表
   DefaultRunProperty (DefaultRunProperty)      默认字格式
   MarginLeft (MarginLeft)                 文本之前距离
   Indent (Indent)                         缩进的度量值
   TextMarkerStyle (TextMarkerSaveInfo)      项目符号类
   SpaceBefore (SpaceBefore)               段前间距
   SpaceAfter (SpaceAfter)                 段后间距
   Lines (Lines)                           行信息
   IndentLevel (IndentLevel)               缩进级别
   TextMarker (TextMarkerStyle)            项目符号
   IndentType (IndentType)                 缩进类型

=== RichTextSaveInfo  →  XML 节点 "RichText"  (5 个成员) ===
   SizeToContent (SizeToContent)           
   ArrangingType (ArrangingType)           
   VerticalTextAlignment (VerticalTextAlignment)      
   TextLines (Paragraphs)                  
   Text (Text)                             纯文本

=== RunSaveInfo  →  XML 节点 "TextRun"  (14 个成员) ===
   Text (Text)                             纯文本
   FontSize (FontSize)                     字号
   FontStyle (FontStyle)                   斜体
   FontWeight (FontWeight)                 加粗
   FontFamily (FontFamily)                 字体
   Background (Background)                 背景色
   Foreground (Foreground)                 前景色
   Opacity (Opacity)                       不透明度
   Decoration (Decoration)                 下划线
   TextEffects (TextEffects)               艺术效果
   Hyerlink (Hyerlink)                     超链接(拼写错误)
   Hyperlink (Hyperlink)                   超链接
   UnderlineBrush (UnderlineBrush)         下划线画刷
   DashStyle (UnderlineDashStyle)          下划线虚线样式

=== ChoiceActivityConfigInfo  →  XML 节点 "ChoiceActivityConfig"  (3 个成员) ===
   Theme (Theme)                           
   Interval (Interval)                     
   ChoiceQuestions (ChoiceQuestions)       

=== ChoiceQuestion  →  XML 节点 "ChoiceQuestion"  (2 个成员) ===
   Title (Title)                           
   OptionItems (OptionItems)               

=== OptionItem  →  XML 节点 "OptionItem"  (2 个成员) ===
   Option (Option)                         
   Answer (Answer)                         

=== GapFillingActivityConfigInfo  →  XML 节点 "GapFillingConfig"  (2 个成员) ===
   Stem (Stem)                             
   InvalidItems (InvalidItems)             

=== PlainContent  →  XML 节点 "PlainContent"  (1 个成员) ===
   Text (Text)                             

=== FillingContent  →  XML 节点 "FillingContent"  (2 个成员) ===
   Items (Items)                           
   TieNumber (TieNumber)                   并列编号

=== Stem  →  XML 节点 "Stem"  (2 个成员) ===
   Id (Id)                                 
   Paragraphs (Paragraphs)                 

=== FillingItemInfo  →  XML 节点 "FillingItem"  (2 个成员) ===
   Id (Id)                                 
   Name (DisplayName)                      

=== Paragraph  →  XML 节点 "Paragraph"  (1 个成员) ===
   Contents (Contents)                     

=== GroupCompetitionActivityConfigInfo  →  XML 节点 "GroupCompetitionConfig"  (3 个成员) ===
   InteractiveTheme (InteractiveTheme)      
   Items (Items)                           
   Difficulty (Difficulty)                 

=== GroupCompetitionItemInfo  →  XML 节点 "GroupCompetitionItem"  (3 个成员) ===
   Id (Id)                                 
   Text (DisplayName)                      
   IsCorrect (IsCorrect)                   

=== JudgeActivityConfigInfo  →  XML 节点 "JudgeConfig"  (3 个成员) ===
   Theme (Theme)                           
   Interval (Interval)                     
   JudgeItems (JudgeItems)                 

=== JudgeItemInfo  →  XML 节点 "JudgeItem"  (3 个成员) ===
   Text (Text)                             
   Contents (Contents)                     
   Answer (Answer)                         

=== TextMatchActivityConfigInfo  →  XML 节点 "TextMatchConfig"  (1 个成员) ===
   MatchItems (MatchItems)                 

=== TextMatchItemInfo  →  XML 节点 "TextMatchItem"  (5 个成员) ===
   Id (Id)                                 
   Text (Text)                             
   MatchId (MatchId)                       
   MatchText (MatchText)                   
   IsInvalid (IsInvalid)                   是否干扰项

=== TieTokenItemsControlCharSaveInfo  →  XML 节点 "TieTokenItemsControlCharSaveInfo"  (6 个成员) ===
   LogicalCenter (Point)              必需   
   Size (Size)                        必需   
   Id (Id)                            必需   
   DisplayName (DisplayName)          必需   
   TieNumber (TieNumber)                   
   Chars (Chars)                      必需   

=== ActivityElementSaveInfo  →  XML 节点 "ActivityItem"  (12 个成员) ===
   ResourceType (ResourceType)             
   ActivityId (ActivityId)                 
   ResourceId (ResourceId)                 
   Source (Source)                         
   Background (Background)                 
   Text (PlaintText)                       
   RichText (Text)                         
   StrokeThickness (StrokeThickness)       
   Stroke (Stroke)                         
   RoundRadius (RoundRadius)               
   TextEditorWidth (TextEditorWidth)       
   Contents (Contents)                     

=== ActivityCharSaveInfo  →  XML 节点 "ActivityCharSaveInfo"  (5 个成员) ===
   LogicalCenter (Point)                   
   Size (Size)                             
   UnderlineLevel (UnderlineLevel)         
   Foreground (Foreground)                 
   Thickness (Thickness)                   

=== ElementRootCharSaveInfo  →  XML 节点 "ElementRootCharSaveInfo"  (3 个成员) ===
   Content (Contents)                      
   LogicalCenter (Point)                   
   Size (Size)                             

=== ActivityLayout  →  XML 节点 "ActivityLayout"  (1 个成员) ===
   Placeholders (Placeholders)             

=== ActivityPlaceholder  →  XML 节点 "ActivityPlaceholder"  (3 个成员) ===
   Rid (Rid)                               
   Type (Type)                             
   Text (Text)                             

=== ActivityResourceContent  →  XML 节点 "Content"  (6 个成员) ===
   FontSize (FontSize)                     
   Foreground (Foreground)                 
   FontFamily (FontFamily)                 
   VerticalOffset (VerticalOffset)         
   HorizontalOffset (HorizontalOffset)      
   Stroke (Stroke)                         

=== ActivityResourceItem  →  XML 节点 "Resource"  (8 个成员) ===
   Id (ResourceId)                         
   Type (Type)                             
   Content (Content)                       
   Path (Path)                        必需   
   Source (Uri)                            
   Stroke (Stroke)                         
   Fill (Fill)                             
   HotspotInfo (HotspotInfo)               

=== ActivityResourceItemExtension  →  XML 节点 "ActivityResourceItemExtension"  (3 个成员) ===
   Index (Index)                           
   Path (Path)                        必需   
   Source (Uri)                            

=== ActivitySaveInfo  →  XML 节点 "Activity"  (7 个成员) ===
   Id (Id)                                 
   Key (Key)                               
   IsPlayAudio (IsPlayAudio)               
   Config (Config)                         
   ActivitySetting (ActivitySetting)       
   ComponentId (ComponentId)               课件组件的ID
   ComponentName (ComponentName)           课件组件的名称

=== ClassifyActivityConfigInfo  →  XML 节点 "ClassifyConfig"  (2 个成员) ===
   Classifies (Classifies)                 
   ClassifyActivityMode (ClassifyActivityMode)      

=== ClassifyInfo  →  XML 节点 "Classify"  (3 个成员) ===
   Id (Id)                                 
   Name (Name)                             
   Items (Items)                           

=== ClassifyItemInfo  →  XML 节点 "Item"  (2 个成员) ===
   Id (Id)                                 
   Name (Name)                             

=== HotspotInfo  →  XML 节点 "HotspotInfo"  (1 个成员) ===
   RelativeOffset (RelativeOffset)         

=== OnlineActivitySaveInfo  →  XML 节点 "OnlineActivity"  (8 个成员) ===
   ActivityId (ActivityId)                 
   Key (Key)                               
   KeyName (KeyName)                       
   Name (Name)                             
   ActivityName (ActivityName)             
   EditUrl (EditUrl)                       
   ChangeThemeUrl (ChangeThemeUrl)         
   OfflineResource (OfflineResource)       

=== AnnotationDataSaveInfo  →  XML 节点 "AnnotationDataSaveInfo"  (3 个成员) ===
   StartOffset (StartOffset)               注释段相对于文档的起始位置
   Length (Length)                         注释段的长度
   AnnotationEditor (AnnotationEditor)      注释编辑器数据

=== AnnotationEditorSaveInfo  →  XML 节点 "AnnotationEditorSaveInfo"  (3 个成员) ===
   RichText (RichText)                     富文本
   IsVisible (IsVisible)                   是否可见
   EditorWidth (EditorWidth)               注释文本控件宽度

=== ClassicalWorkEditorSaveInfo  →  XML 节点 "ClasssiWorksEditorSaveInfo"  (4 个成员) ===
   EditorWidth (EditorWidth)               原文文本控件宽度
   AnnotationData (AnnotationData)         注释数据集合
   MaskData (MaskData)                     蒙层数据集合
   RichText (RichText)                     富文本

=== ClassicalWorkElementSaveInfo  →  XML 节点 "ClassicalWorkElement"  (24 个成员) ===
   WorkId (WorkId)                         音频的ID
   Audio (DownloadAudioVisibility)         下载音频按钮是否显示
   Title (Title)                           标题
   Wiki (Wiki)                             作品wiki
   AuthorWiki (AuthorWiki)                 作者wiki
   Author (Author)                         作者
   Dynasty (Dynasty)                       朝代
   AuthorIntroduction (AuthorIntroduction)      作者介绍
   WorksIntroduction (WorksIntroduction)      作品介绍
   Kind (Kind)                             作品类别（诗、词、曲）
   Content (Content)                       原文
   Translation (Translation)               译文
   ClassicalWorksState (ClassicalWorksState)      古诗词状态
   IsTitleIntroductionShow (IsTitleIntroductionShow)      作品介绍是否展开
   IsAnthorIntroductionShow (IsAuthorIntroductionShow)      诗人介绍是否展开
   ThemeBrush (ThemeBrush)                 主题色
   KeyPointBrush (KeyPointBrush)           标重点颜色
   Editors (Editors)                       编辑器数据
   TranslationOriginalEditors (TranslationOriginalEditors)      译文原文编辑器数据
   TranslationPackUpEditors (TranslationPackUpEditors)      收起模式译文编辑器数据
   TranslationExpandEditors (TranslationExpandEditors)      扩展模式译文编辑器数据
   ComponentId (ComponentId)               课件组件的ID
   ComponentName (ComponentName)           课件组件的名称
   BackgroundId (BackgroundId)             古诗词背景图ID

=== MaskDataSaveInfo  →  XML 节点 "MaskDataSaveInfo"  (2 个成员) ===
   StartOffset (StartOffset)               蒙层段相对于文档的起始位置
   Length (Length)                         蒙层段的长度

=== EnglishWordCardSaveInfo  →  XML 节点 "EnglishWordCard"  (11 个成员) ===
   Word (Word)                        必需   单词
   Soundmark (Soundmark)                   音标
   Semantics (Semantic)                    词义
   Sentences (Sentence)                    例句
   Phrases (Phrase)                        词组
   Synonym (Synonym)                       近义词
   PronounceFileName (PronounceFileName)      发音文件名
   Remark (Remark)                         备注
   ScaleRatio (ScaleRatio)                 缩放比例
   CurrentContentType (CurrentContentType)      当前选中内容类型
   ResourcePattern (WordResourcePattern)      资源呈现信息

=== VocabularyPageSaveInfo  →  XML 节点 "VocabularyPage"  (9 个成员) ===
   Word (Word)                        必需   单词
   Pronounce (Pronounce)                   音标
   PronounceSource (PronounceSource)       发音源
   EnglishWordContentType (SelectedWordDetailType)      当前选中的单词详情内容类型
   Semantics (Semantic)                    释义
   Phrases (Phrase)                        词组
   Sentences (Sentence)                    例句
   Synonym (Synonym)                       近义词
   ResourcePattern (WordResourcePattern)      资源呈现信息

=== Vector3DSaveInfo  →  XML 节点 "Vector3D"  (3 个成员) ===
   X (X)                                   X
   Y (Y)                                   Y
   Z (Z)                                   Z

=== CopyrightBoardExtensionSaveInfo  →  XML 节点 "CopyrightExtension"  (1 个成员) ===
   CopyrightInfos (CopyrightSaveInfos)      

=== CopyrightSaveInfo  →  XML 节点 "Copyright"  (6 个成员) ===
   SlideId (SlideId)                       
   Watermark (Watermark)                   
   WatermarkDeclaration (WatermarkDeclaration)      
   EditTrace (EditTrace)                   
   Origin (Origin)                         
   Addition (Addition)                     

=== JudgeBeAttackedResourceItem  →  XML 节点 "JudgeBeAttackedResource"  (1 个成员) ===
   Type (Type)                             

=== JudgeCustomHead  →  XML 节点 "JudgeCustomHead"  (1 个成员) ===
   Source (Uri)                            

=== JudgeResourcesExtension  →  XML 节点 "JudgeResourcesExtension"  (2 个成员) ===
   RunWayResources (RunWayResources)       
   TopicBoardResources (TopicBoardResources)      

=== JudgeRoleSaveInfo  →  XML 节点 "JudgeRole"  (7 个成员) ===
   Name (Name)                             
   HeadImage (HeadImage)                   
   RunResources (RunResources)             
   WinResources (WinResources)             
   LostResources (LostResources)           
   AttackResources (AttackResources)       
   BeAttackedResources (BeAttackedResources)      

=== ChoiceResourcesExtensionSaveInfo  →  XML 节点 "ChoiceResourcesExtension"  (18 个成员) ===
   BackgroundResources (BackgroundResources)      
   PlayingDefaultResources (PlayingDefaultResources)      
   PlayingInterplayResources (PlayingInterplayResources)      
   PlayingPlay1AttackingResources (PlayingPlay1AttackingResources)      
   PlayingPlay1AttackedResources (PlayingPlay1AttackedResources)      
   PlayingPlay2AttackingResources (PlayingPlay2AttackingResources)      
   PlayingPlay2AttackedResources (PlayingPlay2AttackedResources)      
   PlayedDefaultResources (PlayedDefaultResources)      
   PlayedInterplayResources (PlayedInterplayResources)      
   PlayedPlay1AttackingResources (PlayedPlay1AttackingResources)      
   PlayedPlay1AttackedResources (PlayedPlay1AttackedResources)      
   PlayedPlay2AttackingResources (PlayedPlay2AttackingResources)      
   PlayedPlay2AttackedResources (PlayedPlay2AttackedResources)      
   Play1Resources (Play1Resources)         
   Play2Resources (Play2Resources)         
   PlayingAnimation (PlayingAnimation)      
   QuestionedAnimation (QuestionedAnimation)      
   PlayedAnimation (PlayedAnimation)       

=== PlayedAnimationSaveInfo  →  XML 节点 "PlayedAnimation"  (13 个成员) ===
   MovePixel (MovePixel)                   
   InterplayDuration (InterplayDuration)      
   InterplayRepeat (InterplayRepeat)       
   DeuceDuration (DeuceDuration)           
   DeuceRepeat (DeuceRepeat)               
   Play1AttackingDuration (Play1AttackingDuration)      
   Play1AttackingRepeat (Play1AttackingRepeat)      
   Play1AttackedDuration (Play1AttackedDuration)      
   Play1AttackedRepeat (Play1AttackedRepeat)      
   Play2AttackingDuration (Play2AttackingDuration)      
   Play2AttackingRepeat (Play2AttackingRepeat)      
   Play2AttackedDuration (Play2AttackedDuration)      
   Play2AttackedRepeat (Play2AttackedRepeat)      

=== PlayingAnimationSaveInfo  →  XML 节点 "PlayingAnimation"  (13 个成员) ===
   MovePixel (MovePixel)                   
   DefaultDuration (DefaultDuration)       
   DefaultRepeat (DefaultRepeat)           
   InterplayDuration (InterplayDuration)      
   InterplayRepeat (InterplayRepeat)       
   Play1AttackingDuration (Play1AttackingDuration)      
   Play1AttackingRepeat (Play1AttackingRepeat)      
   Play1AttackedDuration (Play1AttackedDuration)      
   Play1AttackedRepeat (Play1AttackedRepeat)      
   Play2AttackingDuration (Play2AttackingDuration)      
   Play2AttackingRepeat (Play2AttackingRepeat)      
   Play2AttackedDuration (Play2AttackedDuration)      
   Play2AttackedRepeat (Play2AttackedRepeat)      

=== QuestionedAnimationSaveInfo  →  XML 节点 "QuestionedAnimation"  (7 个成员) ===
   MovePixel (MovePixel)                   
   DeuceDuration (DeuceDuration)           
   DeuceRepeat (DeuceRepeat)               
   Play1AdvantageDuration (Play1AdvantageDuration)      
   Play1AdvantageRepeat (Play1AdvantageRepeat)      
   Play2AdvantageDuration (Play2AdvantageDuration)      
   Play2AdvantageRepeat (Play2AdvantageRepeat)      

=== ElementEffectsExtensionSaveInfo  →  XML 节点 "ElementEffects"  (2 个成员) ===
   ShadowTypeName (ShadowTypeName)         阴影类型
   ReflectionTypeName (ReflectionTypeName)      倒影类型

=== SlideNoteSaveInfo  →  XML 节点 "SlideNote"  (1 个成员) ===
   Note (Note)                             Slide备注文本信息

=== AdjustValueSaveInfo  →  XML 节点 "ShapeAdjustValue"  (2 个成员) ===
   Name (Name)                             调整点变量名
   Formula (Formula)                       公式表达式

=== ArcToSaveInfo  →  XML 节点 "PathArcTo"  (4 个成员) ===
   StartAngle (StartAngle)                 开始角度
   SwingAngle (SwingAngle)                 摆动角度
   WidthRadius (WidthRadius)               椭圆半长轴
   HeightRadius (HeightRadius)             椭圆半短轴

=== CubicBezierCurveToSaveInfo  →  XML 节点 "PathCubicBezierCurveTo"  (1 个成员) ===
   Points (Points)                         三次贝塞尔点集

=== CustomGeometryInfoExtensionSaveInfo  →  XML 节点 "CustomGeometryInfoExtension"  (4 个成员) ===
   ShapeGuideList (ShapeGuideList)         几何形状指南列表
   ShapeAdjustValueList (AdjustValueList)      形状调整点列表
   PathList (PathList)                     形状路径列表
   TextBounds (TextBounds)                 文本框范围

=== ImageBrushTileExtensionSaveInfo  →  XML 节点 "ImageBrushTile"  (7 个成员) ===
   HorizontalRatio (HorizontalRatio)       水平缩放
   VerticalRatio (VerticalRatio)           垂直缩放
   HorizontalOffset (HorizontalOffset)      水平偏移
   VerticalOffset (VerticalOffset)         垂直偏移
   ParentWidth (ParentWidth)               父类元素的Width
   ParentHeight (ParentHeight)             父类元素的Height
   TileAlignmentType (TileAlignmentType)      平铺对齐方式

=== LineToSaveInfo  →  XML 节点 "PathLineTo"  (1 个成员) ===
   Point (Point)                           直线终点

=== MoveToSaveInfo  →  XML 节点 "PathMoveTo"  (1 个成员) ===
   Point (Point)                           Path的起点

=== PatternFillBrushExtensionSaveInfo  →  XML 节点 "PatternFillBrush"  (5 个成员) ===
   PresetPattern (PresetPattern)           预设的图案类型
   Background (Background)                 背景色
   Foreground (Foreground)                 前景色
   ParentWidth (ParentWidth)               父类元素的Width
   ParentHeight (ParentHeight)             父类元素的Height

=== QuadraticBezierCurveToSaveInfo  →  XML 节点 "PathQuadraticBezierCurveTo"  (1 个成员) ===
   Points (Points)                         二次贝塞尔点集

=== ShapeGuidePathSaveInfo  →  XML 节点 "ShapeGuidePath"  (6 个成员) ===
   ExtrusionOk (ExtrusionOk)               是否3D绘制
   Width (Width)                           Path的宽度
   Height (Height)                         Path的高度
   Fill (Fill)                             路径的填充
   Stroke (Stroke)                         是否有边框
   Elements (Elements)                     路径元素

=== ShapeGuideSaveInfo  →  XML 节点 "ShapeGuide"  (2 个成员) ===
   Name (Name)                             公式变量名
   Formula (Formula)                       公式表达式

=== TextBoundsSaveInfo  →  XML 节点 "TextBounds"  (4 个成员) ===
   Left (Left)                             左
   Top (Top)                               上
   Right (Right)                           右
   Bottom (Bottom)                         下

=== DocumentPluginsSaveInfo  →  XML 节点 "DocumentPlugins"  (1 个成员) ===
   EasiPluginsMetadata (EasiPlugins)       

=== EasiPluginMetadataSaveInfo  →  XML 节点 "EasiPluginMetadata"  (6 个成员) ===
   PluginId (PluginId)                     
   PluginName (PluginName)                 
   Summary (Summary)                       
   Author (Author)                         
   Size (Size)                             
   Version (Version)                       

=== EffectInkExtenstionSaveInfo  →  XML 节点 "EffectInkExtenstion"  (6 个成员) ===
   EffectType (EffectType)                 特效类型
   InkColor (InkColor)                     笔迹颜色
   InkThickness (InkThickness)             笔迹粗细
   LastLocationOffset (LastLocationOffset)      特效的位置偏移
   OriginBounds (OriginBounds)             生成笔迹特效元素时的原始Bounds(不包含位置偏移)
   OriginTransform (OriginTransform)       生成笔迹特效元素时的原始Transform(不包含位置偏移)

=== DocumentEditTraceInfo  →  XML 节点 "DocumentEditTrace"  (6 个成员) ===
   Author (Author)                         
   Cid (RemoteId)                          
   Name (Name)                             
   SaveType (SaveType)                     
   RecordTime (Time)                       
   Version (Version)                       

=== MaskSegmentSaveInfo  →  XML 节点 "MaskSegmentSaveInfo"  (2 个成员) ===
   StartOffset (StartOffset)               蒙层下标起始点
   Length (Length)                         蒙层长度

=== TextMaskSaveInfo  →  XML 节点 "TextMask"  (1 个成员) ===
   TextMaskSegments (TextMaskSegments)      文本内部蒙层索引信息集合

=== BoardThemeSaveInfo  →  XML 节点 "ThemeForBoard"  (3 个成员) ===
   ThemeId (ThemeId)                       主题Id
   ThemeBrush (ThemeBrush)                 
   CoverThemeBrush (CoverThemeBrush)       

=== SlideThemeSaveInfo  →  XML 节点 "ThemeForSlide"  (1 个成员) ===
   ThemeId (ThemeId)                       主题Id

=== ArrowExtensionSaveInfo  →  XML 节点 "ArrowExtension"  (4 个成员) ===
   Type (Type)                             箭头类型
   ArrowType (ArrowType)                   箭头类型
   Width (Width)                           线端宽度
   Length (Length)                         线端长度

=== ElementAnimationExtensionSaveInfo  →  XML 节点 "ElementAnimationExtension"  (1 个成员) ===
   RepeatCount (RepeatCount)               元素动画重复播放次数

=== LineExtensionSaveInfo  →  XML 节点 "LineExtension"  (2 个成员) ===
   HeadEnd (HeadEnd)                       箭头前端
   TailEnd (TailEnd)                       箭头末端

=== PenSettingExtensionSaveInfo  →  XML 节点 "PenSettingExtension"  (4 个成员) ===
   LineCap (LineCap)                       线段末端的形状
   LineJoin (LineJoin)                     连接两条线或线段的形状
   DashStyle (DashStyle)                   边框虚线类型
   IsArrowDash (IsArrowDash)               箭头是否虚线

=== ShapePathsExtensionSaveInfo  →  XML 节点 "ShapePathsExtension"  (1 个成员) ===
   ShapePathList (ShapePathList)           形状的多绘制路径

=== SlideAnimationAudioExtensionSaveInfo  →  XML 节点 "SlideAnimationAudioExtension"  (1 个成员) ===
   IsHidden (IsHidden)                     是否隐藏Audio元素

=== TextTempExtensionSaveInfo  →  XML 节点 "TextTempExtension"  (1 个成员) ===
   IsNeedTextLocationCustomize (IsTextLocationCustomize)      是否自定义文本框位置

=== MediaTrimExtension  →  XML 节点 "MediaTrimExtension"  (2 个成员) ===
   Start (Start)                      必需   裁剪开始时间位置
   End (End)                          必需   裁剪结束时间位置

=== MindTreeCharSaveInfo  →  XML 节点 "MindTreeCharSaveInfo"  (3 个成员) ===
   Content (Contents)                      
   LogicalCenter (Point)                   
   Size (Size)                             

=== AIToolButtonSaveInfo  →  XML 节点 "AIToolButton"  (9 个成员) ===
   Type (Type)                             
   ElementName (ElementName)               
   EditUrl (EditUrl)                       
   EditButtonText (EditButtonText)         
   EditWindowDefaultSize (EditWindowDefaultSize)      
   PreviewUrl (PreviewUrl)                 
   PreviewWindowDefaultSize (PreviewWindowDefaultSize)      
   DisplayUrl (DisplayUrl)                 
   ImageUri (ImageUri)                     

=== AIToolCardSaveInfo  →  XML 节点 "AIToolCard"  (13 个成员) ===
   Type (Type)                             
   ElementName (ElementName)               
   Text (Text)                             
   EditUrl (EditUrl)                       
   EditWindowDefaultSize (EditWindowDefaultSize)      
   PreviewUrl (PreviewUrl)                 
   PreviewWindowDefaultSize (PreviewWindowDefaultSize)      
   DisplayUrl (DisplayUrl)                 
   ImageUri (ImageUri)                     
   IconUri (IconUri)                       
   ButtonImageUri (ButtonImageUri)         
   RequireCloseButtonAbility (RequireCloseButtonAbility)      
   CanEdit (CanEdit)                  必需   

=== AIToolSaveInfo  →  XML 节点 "AITool"  (12 个成员) ===
   Type (Type)                             
   ElementName (ElementName)               
   AddUrl (AddUrl)                         
   AddWindowDefaultSize (AddWindowDefaultSize)      
   EditUrl (EditUrl)                       
   EditWindowDefaultSize (EditWindowDefaultSize)      
   PreviewButtonText (PreviewButtonText)      
   PreviewUrl (PreviewUrl)                 
   PreviewWindowDefaultSize (PreviewWindowDefaultSize)      
   DisplayButtonText (DisplayButtonText)      
   DisplayUrl (DisplayUrl)                 
   PreviewOrDisplayButtonRect (PreviewOrDisplayButtonRect)      

=== ImageFoldCardSaveInfo  →  XML 节点 "ImageFoldCard"  (10 个成员) ===
   Tag (Tag)                               
   Title (Title)                           
   TitleImage (TitleImage)                 
   TitleDetailImage (TitleDetailImage)      
   Content (Content)                       
   ContentImage (ContentImage)             
   SecondaryContent (SecondaryContent)      
   SecondaryContentImage (SecondaryContentImage)      
   IsCollapsed (IsCollapsed)               收起
   ScaleRatio (ScaleRatio)                 缩放比例

=== QuestionBaseCardSaveInfo  →  XML 节点 "QuestionBaseCard"  (7 个成员) ===
   QuestionSource (QuestionSource)    必需   问题图片资源的路径
   OptionSource (OptionSource)        必需   选项图片资源的路径
   AnswerSource (AnswerSource)        必需   答案图片资源的路径
   AnalysisSource (AnalysisSource)    必需   解析图片资源的路径
   QuestionTypeName (QuestionTypeName) 必需   题目类型
   ScaleRatio (ScaleRatio)                 缩放比例
   ImageScale (ImageScale)                 卡片中图片的缩放比例

=== QuestionCardSaveInfo  →  XML 节点 "QuestionCard"  (1 个成员) ===
   Tag (Tag)                               卡片标记

=== TeachingDrawingBoardSaveInfo  →  XML 节点 "TeachingDrawingBoardCard"  (5 个成员) ===
   Title (Title)                           画板标题
   EditUrl (EditUrl)                  必需   备课端打开画板url
   DisplayUrl (DisplayUrl)            必需   授课端打开画板url
   Thumb (ThumbBase64)                     画板的缩列图Base64
   ThumbUri (ThumbUri)                     画板的缩列图Uri

=== AngleSaveInfo  →  XML 节点 "Angle"  (5 个成员) ===
   PrePoint (PrePoint)                     
   CurPoint (CurPoint)                     
   NextPoint (NextPoint)                   
   Angle (Angle)                           
   LineIntersectionAngle (LineIntersectionAngle)      线段交点夹角

=== ArcGeometrySaveInfo  →  XML 节点 "ArcGeometry"  (4 个成员) ===
   Id (Id)                            必需   几何圆弧的ID
   CenterPoint (CenterPoint)          必需   几何圆弧的圆心点
   StartPoint (StartPoint)            必需   几何圆弧的开始点
   Angle (Angle)                      必需   几何圆弧的圆心角

=== ChemicalFormulaCharSaveInfo  →  XML 节点 "ChemicalFormulaCharSaveInfo"  (2 个成员) ===
   LogicalCenter (Point)                   
   Size (Size)                             

=== CurveSaveInfo  →  XML 节点 "Curve"  (3 个成员) ===
   Line (Line)                             几何上的直线
   Arc (Arc)                               几何上的圆弧
   Ellipse (Ellipse)                       几何上的椭圆

=== EllipseGeometrySaveInfo  →  XML 节点 "EllipseGeometry"  (5 个成员) ===
   Id (Id)                            必需   几何椭圆的ID
   CenterPoint (CenterPoint)          必需   几何椭圆的圆心点
   APoint (APoint)                    必需   几何椭圆的半长轴点
   BRatio (BRatio)                    必需   几何椭圆的半短轴与半长轴的比值
   BPointId (BPointId)                必需   几何椭圆的半短轴点的ID

=== GeometrySaveInfo  →  XML 节点 "Geometry"  (13 个成员) ===
   Points (Points)                         点集
   Curves (Curves)                         几何上的线
   Id (Id)                                 几何的ID
   Type (Type)                             类型
   LineType (LineType)                     线型
   StrokeThickness (StrokeThickness)       粗细
   Stroke (Stroke)                         边框颜色
   SegmentType (SegmentTypeLegacy)         线段类型
   NewSegmentType (SegmentType)            线段类型
   AngleOfEllipse (AngleOfEllipse)         圆心角
   SweepDirection (SweepDirection)         圆弧的旋转方向
   IsLargeArc (IsLargeArc)                 是否为大弧
   RadiusVisible (RadiusVisible)           是否显示圆规半径

=== HanziCardSaveInfo  →  XML 节点 "HanziCard"  (5 个成员) ===
   HanziList (HanziInfoList)               汉字列表
   IsInHandWriteMode (IsInHandWriteMode)      是否是手写模式
   Character (Hanzi)                  必需   汉字
   Pinyin (Pinyin)                         拼音
   PronounceList (PronounceList)           发音列表

=== IdPointSaveInfo  →  XML 节点 "IdPoint"  (3 个成员) ===
   Id (Id)                            必需   点的ID
   X (X)                              必需   X坐标
   Y (Y)                              必需   Y坐标

=== IntersectionPointSaveInfo  →  XML 节点 "IntersectionPoint"  (3 个成员) ===
   IdPoint (IdPoint)                  必需   交点的坐标和ID
   GeometryIdA (GeometryIdA)          必需   生成交点的几何A的ID
   GeometryIdB (GeometryIdB)               生成交点的几何B的ID

=== LineGeometrySaveInfo  →  XML 节点 "LineGeometry"  (3 个成员) ===
   Id (Id)                            必需   几何线的ID
   StartPoint (StartPoint)            必需   几何线的开始点
   EndPoint (EndPoint)                必需   几何线的结束点

=== LineIntersectionAngleSaveInfo  →  XML 节点 "LineIntersectionAngle"  (4 个成员) ===
   Id (Id)                            必需   线段交点的ID
   IsLine1Reverse (IsLine1Reverse)    必需   指向线段1的开头
   IsLine2Reverse (IsLine2Reverse)    必需   指向线段2的开头
   StartForLine2 (StartForLine2)      必需   夹角从线2转到线1

=== MarkSaveInfo  →  XML 节点 "Mark"  (3 个成员) ===
   MarkText (TextSaveInfo)                 
   MarkPosition (MarkPosition)             
   MarkPositionPoint (IdPoint)             

=== MathExpressionSaveInfo  →  XML 节点 "MathExpression"  (2 个成员) ===
   MathText (MathText)                     函数表达式的数学纯文本
   ID (ID)                                 函数表达式对应的ID

=== MathFormulaCharSaveInfo  →  XML 节点 "MathFormulaCharSaveInfo"  (3 个成员) ===
   MathFormulaSaveInfo (MathFormulaSaveInfo)      
   LogicalCenter (Point)                   
   Size (Size)                             

=== MathFunctionSaveInfo  →  XML 节点 "MathFunction"  (2 个成员) ===
   FuncViewerSaveInfo (FuncViewerSaveInfo)      函数式集合数据
   MathExpressionCollection (MathExpressionCollection)      

=== PaintPathNodeSaveInfo  →  XML 节点 "PaintPathNode"  (3 个成员) ===
   Id (CurveId)                       必需   路径曲线的ID
   EndPointId (EndPointId)            必需   路径曲线的终点ID
   Reverse (Reverse)                  必需   是否反向

=== PaintSaveInfo  →  XML 节点 "Paint"  (5 个成员) ===
   PaintPoint (PaintPoint)                 
   PaintBrush (PaintBrush)                 
   Opacity (Opacity)                       不透明度
   PaintPathData (PaintPathData)           填充的路径信息
   PaintGeometry (PaintGeometry)           填充的Geometry

=== PinyinCardSaveInfo  →  XML 节点 "PinyinCard"  (10 个成员) ===
   Pinyin (Pinyin)                    必需   拼音
   TonePinyin (TonePinyin)            必需   声调
   IsTonePinyinsVisible (IsTonePinyinsVisible)      声调是否可见
   PronounceList (PronounceList)           发音列表
   PinyinInfoList (PinyinInfoList)         拼音数据列表
   IsDisplayMode (IsDisplayMode)      必需   
   Brushes (Brushes)                       
   LineColor (LineColor)                   线条颜色
   Background (Background)                 背景颜色
   Opacity (Opacity)                       透明度

=== ResourceSaveInfo  →  XML 节点 "Pronounce"  (2 个成员) ===
   Name (Name)                             资源名
   Source (Source)                         资源标识

=== RuledPaperSaveInfo  →  XML 节点 "RuledPaper"  (5 个成员) ===
   Words (Words)                           
   RichText (RichText)                     
   LineColor (LineColor)                   线条颜色
   Background (Background)                 背景颜色
   Opacity (Opacity)                       透明度

=== ScienceFormulaSaveInfo  →  XML 节点 "ScienceFormula"  (8 个成员) ===
   Foreground (Foreground)                 颜色
   MathML (MathML)                         数学公式描述数据
   Bounds (Bounds)                    必需   数学公式的尺寸数据
   FontFamily (FontFamily)                 文本字体
   FontSize (FontSize)                     文本字体大小
   FontStyle (FontStyle)                   文本字体FontStyle
   FontWeight (FontWeight)                 文本字体加粗
   Opacity (Opacity)                       透明度

=== SolarSystemPinSaveInfo  →  XML 节点 "SolarSystemPin"  (3 个成员) ===
   PinPosition3D (PinPosition3D)           三维标注的位置
   PinPosition2D (PinPosition2D)           二维标注的位置
   Annotation (Annotation)                 标记内容

=== SolarSystemPinsSaveInfo  →  XML 节点 "SolarSystemPins"  (2 个成员) ===
   Key (Key)                               每个星系中标记对应的key值
   MapPins (MapPins)                       地图标记

=== SolarSystemResourceSaveInfo  →  XML 节点 "SolarSystemResource"  (2 个成员) ===
   Key (Key)                               资源关键字
   Uri (Uri)                               资源路径

=== SolarSystemTextureSaveInfo  →  XML 节点 "SolarSystemTexture"  (2 个成员) ===
   Key (Key)                               纹理关键字
   Brush (Brush)                           纹理画刷

=== TagSaveInfo  →  XML 节点 "Tag"  (3 个成员) ===
   StartPoint3D (StartPoint3D)             三维标记的起始点
   StartPoint (StartPoint)                 二维标记的起始点
   TagContent (TagContent)                 标记内容

```
