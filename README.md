# 智能排班系统

一个**零第三方依赖**（纯 Python 标准库 + SQLite）的本地排班与考勤统计系统，面向小团队的值班/排班场景。启动后自动打开浏览器，在网页上完成名单、人员、权限、排班任务、自动排班、考勤录入、顶班、统计全流程。

- 技术栈：**Rust**（`axum` + `tokio` + `rusqlite`/ bundled SQLite）、原生 HTML/CSS/JS 前端
- 运行形态：单二进制（服务端 4MB / 桌面客户端 Tauri 9.9MB），无运行时依赖
- 数据存储：SQLite 单文件 `data.db`（便于备份拷贝）

---

## 目录

- [一、需求文档](#一需求文档)
  - [1.1 背景与目标](#11-背景与目标)
  - [1.2 术语](#12-术语)
  - [1.3 功能需求](#13-功能需求)
  - [1.4 业务规则与约束（不变量）](#14-业务规则与约束不变量)
  - [1.5 非功能需求](#15-非功能需求)
- [二、数据模型](#二数据模型)
- [三、API 一览](#三api-一览)
- [四、运行与打包](#四运行与打包)
- [五、测试](#五测试)
- [六、数据安全与备份](#六数据安全与备份)
- [七、目录结构](#七目录结构)

---

## 一、需求文档

### 1.1 背景与目标

团队存在多类值班/排班任务（如「日常值班排班」「机动支援排班」），需要：

1. 按**名单**维护人员，人员具备不同**权限**（消防/电工/急救/驾驶/厨师）与所属**类别**；
2. 系统**自动排班**，并保证**公平**（长期人均工作量均衡）、满足权限与在岗约束；
3. 支持**手工调整**班次、**顶班**（他人替补）与**撤销**；
4. 记录**请假/不在岗/其他考勤事件**，并在统计中按**加权分数**体现；
5. 提供**统计**：按排班表（任务）分区，展示每人的班次数与分数明细与合计；
6. 所有配置（权限、类别、考勤类型）与业务数据**持久化到数据库，不因重启/升级丢失**。

**目标**：一个离线可用、免安装、单文件即可部署、数据可整体拷贝迁移的排班系统。

### 1.2 术语

| 术语 | 含义 |
|---|---|
| 名单（roster） | 一组人员的集合，一个排班任务绑定一个名单 |
| 人员（person） | 属于某个名单，拥有多个权限、一个可选首选权限、一个类别 |
| 权限（permission） | 如 消防、电工、急救…；岗位可要求**多个**权限，人员需**全部满足**才能上该岗 |
| 类别（category） | 一组默认权限（如「管理岗」=全部技能），可快速给人员套用 |
| 任务/排班表（task） | 一个排班表就是一个任务，绑定一个名单，含若干**班次时段** |
| 班次时段（slot） | 如「早班 08:00-16:00」，一个任务内可有多个时段 |
| 岗位（position） | 班次内的具体岗位，可要求**多个权限**（需全部满足；为空=不限） |
| 排班（schedule） | 某天某岗位安排某人 |
| 考勤类型（att_kind） | 正常 / 事假 / 病假 / 缺勤 等，含**权重**与**是否不在岗** |
| 考勤记录（attendance） | 某人某天的考勤类型与事由 |
| 顶班（cover） | 让一人替代原本排班的人上某一岗位 |
| 分数/权重 | 一年内按考勤类型权重累计的工作量分值 |

### 1.3 功能需求

标记：`[已实现]`

#### FR-1 名单管理
- 新建/重命名/删除名单；删除时需明确对下属人员的处理。
- 名单用于给排班任务提供候选人员集。

#### FR-2 人员管理
- 在名单下新建/编辑/删除人员，字段：姓名、工号、电话、备注、**权限集合**、**首选权限**、**类别**。
- 选择「类别」时可一键套用该类别默认权限与首选权限；也可逐项自定义。
- 人员的权限决定其可被排到哪些岗位。
- **批量导入**：人员页支持「导入 Excel」（`.xlsx`/`.xls`/`.ods`，也兼容 CSV）；
  按表头自动识别列：`姓名`（必填）、`工号`、`电话`、`类别`、`权限`、`首选权限`、`备注`，
  权限可用 `、，,;；/` 或空格分隔。空姓名行与重复工号会跳过，未知类别/权限会给出警告。
  「下载模板」可获取标准表头示例。
- **删除采用软删除（停用）**：仅将人员置为 `status='disabled'` 并记录 `deleted_at`，**不删除**其历史排班与考勤记录；停用者不再出现在排班候选（`load_roster`）中，可随时**恢复**。
- 人员页提供「显示已停用」开关（持久化于设置 `show_disabled`），可查看并恢复停用人员；列表对停用者标灰并显示「已停用」标签。

#### FR-3 权限管理
- 新增/重命名/删除权限（默认 消防/电工/急救/驾驶/厨师）。
- 删除权限时**级联清理**：引用该权限的人员 `perm_ids/preferred_perm_id`、类别 `perm_ids`、岗位 `perm_id`。
- 权限顺序可用（`sort`）影响展示与默认类别组合。

#### FR-4 人员类别管理
- 维护类别：名称、包含的权限集合、默认首选权限（默认 管理岗/技术岗/操作岗/辅助岗/见习岗/外包岗）。
- 人员选择类别后自动带出权限；类别可改名与调整权限组合。
- 注：当前类别的「新增/删除」未开放接口，仅支持编辑现有类别。

#### FR-5 排班任务
- 新建任务：名称 + 所属名单。
- 为任务配置**多个班次时段**（起止时间）与每个时段的**岗位**（岗位名 + 点「＋权限」弹窗勾选**多个权限**，人员需**全部满足**才能胜任该岗；已选权限以标签展示，权限多时不占版面）。
- 一个排班表 = 一个任务。

#### FR-6 自动排班
- 按月生成：`生成(year, month)`，覆盖该月该任务的排班。
- **增量重排（可选）**：`生成(year, month, start_date)`，当 `start_date` 落在该月内时，**只重排 `start_date` 至月末**的排班，`start_date` 之前的排班**原样保留**；已排段会作为公平性基准（每人已排次数预填），使新增/减少人员后该日之后的排班重新均分。不传 `start_date` 时为整月覆盖（行为不变）。`start_date` 若不在该月内则报错。
- 约束与优先级见 [1.4 业务规则](#14-业务规则与约束不变量)。
- 生成结果附带 `warnings`（如某天某岗位无人可排），供人工干预；增量模式下另返回 `incremental=true` 与 `kept_days`（保留天数）。

#### FR-7 手工调整排班
- 在排班网格中把某人指派到某天某岗位。
- 同任务内：从原岗位**移动**到目标岗位（一人一天一岗）；跨任务：时间重叠拦截，不重叠则按 `multi_shift` 放行。
- 调整时**已排人员仍可作为候选项**，但需保留「已经排过」的提示。

#### FR-8 考勤 / 不在岗录入
- 单条录入：某人某天某考勤类型 + 事由。
- **起止日期批量录入**：某人从 X 号到 Y 号不在，类型与事由一次录入，逐日写入。
- 考勤类型为「不在岗」时，该人在对应日期不参与自动排班。

#### FR-9 顶班
- **建议候选**：列出名单中**全部**有权限人员（不只未排班的），标注该人当天的已排情况与分数。
- 建议规则：在「合格（有权限、未在同岗位冲突）」的候选中，取 `(年度总分, 人员ID)` 最小者作为**建议人员**。
- 应用顶班：被顶岗位原排班者记为被顶；顶班者在**同任务内自动移入**本岗位；跨任务仍按「每人每天一班」拦截（提示 `该人员当天已在其他任务排班`）。
- 允许选择**当天已排人员**或**昨天上过同一班次的人**（连续两天同班次放宽为软偏好，不再硬拦）。
- **撤销顶班**：恢复原排班。

#### FR-10 统计
- 一级分区 = **排班表（任务）**；组内 = 该排班表所用名单的**全部人员**（含 0 班次者）。
- 未参与任何排班的人员归入「未参与排班」分组。
- 组头显示：`排班表：任务名 · 名单：名单名（N 人）`。
- 每人明细：各考勤类型计数、**总班次**、**总分数**（按该任务/人员分开累计）。
- 小计按排班表汇总；全员合计计**唯一人数**与排班表数。
- 分区与考勤分组支持**折叠**，且折叠状态需**持久**（重渲染后不丢失）。
- 时间维度：可按**年份**查看（当前年 / 前两年 / 全部）；选定年份后还可按**月份**查看（1–12 月 / **全部月份**）。
  - 「全部月份」= 整个所选年份（与旧的年维度一致）；「全部（年份）」= 历年合计，此时月份选择禁用（方案 A）。

#### FR-11 考勤类型配置
- 在「设置」页可视化增删改考勤类型：名称(label)、权重(weight)、是否不在岗(unavailable)。
- `normal`（正常）行锁定，不可删除。
- 保存即生效并持久化；排班、统计、顶班均实时读取最新配置。

#### FR-12 数据持久化与备份
- 「设置」页提供「**下载数据库备份**」按钮，调用 `GET /api/backup/download`：服务端用 `VACUUM INTO` 生成一致性快照后回传，WAL 模式下也不会出现半写文件；停机后可直接用它替换 `data.db` 还原。
- 人员名单、统计、排班表均支持一键导出 Excel（`/api/.../export`），导出的名单 xlsx 可反向导入。
- 权限、类别、考勤类型、名单、人员、任务、排班、考勤**全部落库**。
- 启动初始化幂等（`CREATE TABLE IF NOT EXISTS` + 仅空表写默认值），**重启/升级不覆盖已有配置**。
- 详见 [六、数据安全与备份](#六数据安全与备份)。

#### FR-13 排班规则设置（可配置）
- 「设置」页提供「排班规则」开关：**允许多班次**（设置键 `multi_shift`）。
- **开启（默认）**：允许同一人当天在不同任务（排班表）承担**时间不重叠**的多段班次（如 A表 12:00-14:00 + B表 14:00-16:00）；**时间重叠仍拦截**；**同一任务内仍为「一人一岗」**。
- **关闭**：**每人每天最多一班**，跨任务/跨时段均拦截（原 `busy_any` 语义）。
- **开启**：允许同一人当天在不同任务（排班表）承担**时间不重叠**的多段班次；**同一任务内仍保持「一人一岗」的移动语义**（在排班网格内调整是“移动”而非新增）。
- **时间重叠始终拦截**（与开关无关）：同一人时间上冲突的时段不可同时排。
- **同任务不连续两天排同一班次**（设置键 `avoid_repeat_slot`，**默认 `1`＝开启**）：开启时，自动排班与手工指派都会拦「昨天上过同一时段的人今天再上同一时段」；关闭后允许连着上同一班次。
- **顶班允许一人一天多班**（设置键 `cover_multi_shift`，默认 `0`）：**仅影响顶班**。开启后顶班人无需让出自己当天的班，可同时保留原班并接手被顶班次（**时间不重叠**，重叠仍拦截）。**不改变自动排班算法**（仍以均匀分配为主）。
- 开关值持久化于 `settings` 表，通过 `/api/settings` 读写；排班生成与手工指派、顶班实时读取最新值。

#### FR-14 数据自检
- 「设置」页提供「数据自检」按钮，调用 `GET /api/selfcheck`。
- 检查项：孤立引用（记录指向已删除对象）、跨任务同日冲突（**仅当多班次关闭时**计入问题）、时间区间重叠、同一岗位同日多条底班、顶班指向不存在的底班、非法考勤类型、权限引用失效。
- 返回 `{ok, issues, settings, checks, counts}`；开启多班次后，正常的跨任务同日排班降级为信息项，不再计入 `issues`。
- 「**一键修复悬空顶班**」按钮调用 `POST /api/selfcheck/repair`：对「`cover_of` 找不到底班」的孤立顶班行，若该岗位当天已有其它底班则删除，否则**升为底班**。
- 约定：`cover_of` 存的是**被顶人的 `person_id`**（不是排班行 id）。

#### FR-15 节假日与周末（独立「日历」页）
- 顶栏「日历」页提供整月可视化：节假日红、周末灰、调休上班蓝，点击任意日期即可修改类型/名称，支持「批量到结束日期」与「恢复默认」。
- 同页可直接维护公司日历规则（周末模式、周末系数、节假日系数、夜班系数与时段），并在线更新/预览/导出/恢复法定节假日。
- 原「设置」页不再放置日期编辑，避免拥挤。
- 日历把每天分为 **工作日 / 周末 / 法定节假日 / 调休上班**；只把「例外」存库，其余按周末规则自动推算。
- **周末规则**三选一：固定周六日（可自定义哪几天）、大小周（可设小周锚点）、无周末（天天上班）。
- **法定节假日**：内置 2025/2026 数据；支持**按年或按月**在线更新（多镜像自动回退），也可导入 JSON/CSV；公司自定义日期优先级最高，不会被覆盖。
- **节假日值班加权**：总分 = 考勤权重 × 日期系数（周末默认 1.5、节假日默认 2.0，可调、可关）。
- 排班日历/列表/打印标注节假日名称；统计增加「工作日/周末/节假日班次」；Webhook 返回 `day_type`/`holiday_name`。

#### FR-17 计分系数与场景库（一期）
- **单班得分 = 考勤权重 × 日期系数 × 夜班系数**，统一用于统计、顶班建议与自动排班公平性。
- 日期系数：工作日 1、周末 1.5、节假日 2.0（可调）；夜班系数默认 1.0，夜班时段默认 22:00–06:00（可调）。**所有排班表默认都参与**。
- **按排班表覆盖**：可在任务编辑中改为「独立权重」，单独设置周末/节假日/夜班系数（留空用全局）。
- **12 种场景库**（行政 / 倒班值守 / 特殊），一键配置周末规则、系数、停排策略、轮转方式，并在需要时自动生成节假日加强岗；应用前显示影响范围与 **24 小时岗停排空岗风险**。
- 自动排班按「加权负担」优先均衡，避免同一人反复承担节假日/夜班。

#### FR-22 快速开始（新手 3 步）
- 任务页顶部「快速开始」：**选值守方式 → 选名单/起名 → 生成排班**，自动创建排班表并生成当月排班。
- 四种常见方式：行政班（周末+节假日休）、24 小时值守（三班倒）、全年无休、上一休二。
- 首次使用会在任务页显示引导条，可「不再提示」。

#### FR-25 运维增强
- **Webhook 节流**：4 秒内多次写操作合并为一条通知；失败只记日志，不影响操作；设置页可看最近投递结果。
- **备份还原（高危二次确认）**：备份列表「还原」需**完整输入备份文件名 + 重新输入管理员口令**；必须先设置口令；还原前自动再备份一次当前数据；还原会同时恢复备份当时的访问口令。备份卡片支持配置异地目录与「校验备份」（完整性检查）。
- **全量导出**：一键导出 JSON（所有表，不含口令），用于归档/迁移。
- **场景撤销**：应用场景后可一键恢复到应用前的周末规则/系数与各排班表策略。
- **口令限速**：同一 IP 连续输错 8 次，锁定 5 分钟。
- **性能**：连接池复用 + 审计按日期范围快照；统计页新增 Top 10 总分图表。
- **CI**：`ci.sh` / GitHub Actions 跑单测、服务端构建、前端与脚本语法检查。

#### FR-27 请假 / 换班审批
- 任何登录账号（含只读）都可提交申请；管理员/排班员审批。
- **请假**通过后自动写入考勤，并返回当天需要顶班的班次 + 前 3 名候选顶班人（按历史计分排序，标注冲突/需轮动）；审批弹窗可直接选人安排顶班，或「去考勤页」直达对应日期并高亮岗位。
- **换班**通过后自动对调两人当天的排班（存在顶班关系时要求先撤销顶班）；任一方当天已登记不在岗时拒绝换班，提示先处理考勤。
- **撤销通过**：已通过的申请可回滚——请假删除对应考勤、换班换回原排班；已有顶班安排或排班/考勤已被修改时拒绝自动回滚并提示手工处理，操作写入审计。
- 申请状态：待审批 / 已通过 / 已拒绝 / 已撤销 / 已撤销通过；审批记录带操作人。

#### FR-28 排班约束（生成 + 手工）
- 可配置：**最小休息小时**、**最大连续上班天数**、**每人每月班次上限**、**每月工时上限**（0=不限制）。
- 作用于自动排班、手工指派、顶班；超出时给出明确原因。

#### FR-29 ICS 订阅与月度报表
- 任务/个人排班可生成 **ICS 订阅地址**（`?token=` 令牌），手机日历/Outlook 可直接订阅。
- **月度报表 xlsx**：排班明细 / 统计 / 考勤 三个工作表。

#### FR-26 多用户与角色（商业化基础）
- **账号**：`users` 表，密码 **Argon2id** 哈希；用户名唯一。
- **角色**：
  - `admin` 管理员：全部权限（设置、用户、场景、备份还原、审计）
  - `scheduler` 排班员：排班、考勤、顶班、日历、人员/名单；**不能**改设置/用户/备份还原/场景
  - `viewer` 只读：仅查看
- **登录**：用户名+密码 → 会话 token（7 天）；`POST /api/login`、`/api/logout`、`GET /api/me`。
- **首次初始化**：没有任何用户且未设旧口令时进入「待初始化」，页面顶部可「创建管理员」（`POST /api/setup`）。
- **迁移**：若库里已有旧 `admin_token` 且还没有用户，首次启动会自动创建 `admin` 用户（密码=旧口令）。
- **审计操作人**：审计记录新增 `actor`/`ip`，操作记录页显示"谁改的"；登录、退出、初始化、修改设置、用户管理、场景应用/保存均会记录（登录失败也会记录来源 IP）。
- **按名单授权**：设置项 `roster_scope_enabled=1` 后，非管理员账号只能看到 `user_rosters` 分配给自己的名单及其排班表/人员；跨名单的任务/人员/特殊时段接口返回 403；统计、考勤、报表、日历、备份、审计、设置、用户管理在该模式下仅管理员可用。用户管理每行「名单」可勾选授权范围。
- 旧 `admin_token` 仍保留为兼容/脚本令牌（写操作带 `X-Admin-Token`），但页面统一走账号登录。

#### FR-24 只读与登录
- 设置口令后，所有人打开页面默认**只读**；顶部黄色状态条提示「修改需管理员登录」。
- 点「管理员登录」输入口令后变为管理员（绿色状态条），可正常修改；可「退出登录」回到只读。
- 只读时仍可查看所有页面与数据；编辑入口会先要求登录，登录后自动继续刚才的操作。

#### FR-23 界面简化
- **设置页常用/全部**：默认只显示常用项（外观、排班规则、人员显示、排班场景）；口令、Webhook、备份、审计、自检、考勤类型等在「全部设置」。
- **任务编辑高级折叠**：默认只显示「基本信息 / 班次时段 / 排班覆盖」；权重、轮转、特殊时段、加强岗收进「高级设置」，已配置时显示数量标记。

#### FR-18 轮转规则（二期）
轮转模式四种，均只影响**自动排班**（手工指派仍可用）：
- **不轮转**：按加权负担均衡。
- **上 X 休 Y**：按人员序号错峰休息，适用「上一休二」等。
- **固定班别**：人员按顺序固定到各时段（如固定白班/夜班）。
- **班次轮换（四班三运转）**：按「每班连续 X 天 × 组数 G，全轮后休 Y 天」自动轮换白/中/夜班；例如 2 天 × 4 组、休 2 天 = 8 天周期，每天恰好 3 组覆盖 3 个班次。系统会把同一班次块**指定到同一人**（不会被“不连续同班次”规则打散）；固定班别同样按组内顺序轮休。

#### FR-19 特殊时段（三期）
- 任务可添加日期段覆盖：旺季/检修期/项目期临时改为「全年无休 / 仅工作日 / 跳过节假日」，结束后自动恢复。
- 生成排班与排班表「停排」判断都会使用所在日期的特殊时段策略。

#### FR-20 节假日/周末加强岗（三期）
- 岗位可设「仅排日期」：每天 / 仅节假日 / 仅周末。适合节假日加强岗、周末巡查岗。
- 任务编辑提供「**自动添加加强岗**」：为每个时段批量生成仅节假日/仅周末岗位（重复会自动跳过）。
- 「节假日加强岗」场景会把排班表设为**每天排班**并为所有排班表自动生成加强岗位（否则节假日停排时加强岗用不上）。

#### FR-21 自定义场景（三期）
- 可把当前「周末规则 + 系数 + 停排策略」另存为自定义场景，随时一键应用；支持删除。

#### FR-16 排班场景与停排
- **按排班表**设置覆盖策略：`all_days`（全年无休）/ `workdays`（跳过周末+节假日）/ `off_holiday`（跳过节假日）/ `custom`（勾选跳过周末/节假日）。停排日**完全不生成排班**。
- **四种公司场景一键向导**：① 按法定节假日放假（周末上班）② 法定节假日+双休 ③ 全年无休 ④ 全年无休+节假日系数；会同时配置周末规则、加权和所有排班表的覆盖策略。
- 生成排班前**先预览**：返回将排/停排天数与明细，二次确认后再写库（`dry_run`）。
- 日历/列表对停排日显示「停排」遮罩与原因；停排日仍可**临时手工安排**，需二次确认。

### 1.4 业务规则与约束（不变量）

排班/顶班必须满足：

1. **每人每天最多一班**：同一任务内恒定。当「允许多班次」（`multi_shift`）**开启（默认）**时，放宽为「**跨任务间时间不重叠即可**」；**关闭**时跨任务也拦截。无论开关如何，**时间重叠始终拦截**，且同一任务内始终「一人一岗」（见 [FR-13](#fr-13-排班规则设置可配置)）。
2. **岗位权限匹配**：人员权限须包含岗位要求的权限（岗位权限为空=不限）。
3. **不在岗不排班**：考勤类型 `unavailable=1` 的人员当天不参与排班。
4. **同任务不连续两天同一班次**：昨天上过的班次，今天不排（自动排班为硬约束；顶班时放宽为软偏好）。**可在「排班规则」关闭**（设置键 `avoid_repeat_slot`，默认开启）。
5. **公平性**：候选排序键（越小越优先）：
   `本月已排次数 → 本时段已排次数 → 偏好匹配 → 年度总分 → 人员ID`
   - 本月已排次数为主键，保证同月内人人均分；
   - 本时段已排次数为次键，保证同一人在**各时段间**也尽量均分（避免某人总上夜班 / 从不上早班）；
   - 年度总分（按权重累计）为后续键，保证跨月/跨年公平；
   - 岗位按**权限可选人数**从少到多处理，优先满足权限受限岗位；相同可选人数时按日期**轮换时段优先序**，使人手不足时「空档时段」逐日轮换、所有时段长期都有覆盖。
6. **年度分数**：按考勤类型权重累计，权重可由「设置」页配置（默认：正常 1.0 / 事假 0.8 / 病假 0.5 / 缺勤 0）。

### 1.5 非功能需求

- **NFR-1 依赖**：单二进制交付，目标机无需安装运行时（SQLite 静态链接进二进制）。
- **NFR-2 离线**：完全本地运行，绑定 `127.0.0.1`，不联网。
- **NFR-3 部署**：服务端单二进制（4MB）/ 桌面客户端（Tauri 9.9MB）；`deploy_rust.sh` 一键滚动部署。
- **NFR-4 可迁移**：数据集中在单个 `data.db`，拷贝即迁移。
- **NFR-5 兼容**：Linux x86_64（musl 全静态）；无 GPU 环境已内置软件渲染兼容。
- **NFR-6 可测试**：提供 `selftest.py` 与 E2E 脚本。
- **NFR-7 免缓存**：静态资源 `Cache-Control: no-store`，避免升级后浏览器读到旧页面。
- **NFR-8 端口**：默认 `8686`，可用环境变量 `WORKDAY_PORT` 覆盖；端口被占用时视为「已在运行」并打开浏览器。
- **NFR-9 移动端**：窄屏（≤820px / ≤480px）自适应——顶栏导航换行、双栏变单列、列表表格在卡片内横向滚动、排班表纵向滚动；手机浏览器可直接使用。
- **NFR-10 传输压缩**：文本响应（HTML/CSS/JS/JSON）按 `Accept-Encoding` 自动 gzip（静态 `app.js` 约 96KB→25KB），客户端不支持时回退明文。
- **NFR-11 可观测**：非静态请求逐条打印访问日志（方法、路径、状态码、耗时），耗时单位 ms；`/static/*` 不打印以免刷屏。
- **NFR-12 优雅退出**：同时响应 `SIGTERM` 与 `Ctrl+C`，K8s 滚动升级时先接受完在途请求再退出（配合 `preStop: sleep 3` 与 `terminationGracePeriodSeconds: 20`），实测滚动升级期间零失败。
- **NFR-13 错误收口**：所有未预期异常统一返回 `500 {"error":"服务器内部错误（详情见服务端日志）"}`，详细错误只写服务端日志，避免泄露内部实现。
- **NFR-14 多用户鉴权**：未登录可查看；写操作按角色放行（admin/scheduler/viewer）。页面登录走会话 token（`X-Session-Token`），旧 `admin_token` 作为兼容令牌保留。未初始化（无用户且无旧口令）时为开放模式，顶部提示创建管理员。
- **NFR-15 审计与撤销**：排班调整、顶班、考勤、人员变更等写操作在事务内做行级前后快照，记录到 `audit` 表；支持按记录撤销（只回滚该次改动的行），并标记 `undone` 防重复撤销。
- **NFR-16 自动备份**：服务启动后每小时检查一次，每天自动 `VACUUM INTO` 到数据库同级的 `backups/`，按 `backup_keep` 保留最近若干份；设置页可查看/下载/立即备份。
- **NFR-21 异地备份与校验**：设置 `backup_mirror_dir`（绝对路径，通常挂载 NAS）后，每次备份会同步复制到该目录并按同一 `backup_keep` 裁剪；`POST /api/backup/verify` 逐一打开本地与异地备份执行 `PRAGMA integrity_check`，返回文件、大小、表数量与损坏原因。
- **NFR-17 主动通知**：配置 `webhook_url` 后推送文本通知，**4 秒内的多次变更会合并成一条**，避免刷屏；**自动适配企业微信 / 钉钉 / 飞书** 群机器人格式；最近 200 次投递结果可在设置页查看（`/api/webhook/logs`）。
- **NFR-18 下载鉴权**：口令启用后，完整数据库备份与 Excel 导出同样需要口令（前端用带鉴权的 fetch 下载，无口令时弹窗输入）。
- **NFR-19 审计留存**：`audit_keep` 控制操作日志保留条数（默认 5000），超出自动清理最旧记录。
- **NFR-20 可观测探针**：`/healthz` 做 DB 探测供 K8s 探针使用；`/api/version` 返回版本、时区、数据库路径与进程号。

---

## 二、数据模型

单文件 SQLite（`data.db`），核心表：

| 表 | 关键字段 | 说明 |
|---|---|---|
| `permissions` | `id, name, sort` | 权限字典（默认 消防/电工/急救/驾驶/厨师） |
| `categories` | `id, name, perm_ids(JSON), preferred_perm_id` | 人员类别与默认权限（默认 管理岗~外包岗） |
| `rosters` | `id, name` | 名单 |
| `persons` | `id, roster_id, name, code, phone, category_id, perm_ids(JSON), preferred_perm_id, remark, status, deleted_at` | 人员；`status`=`active`/`disabled`（软删除），`deleted_at` 记录停用时间 |
| `tasks` | `id, name, roster_id, staffing_mode, skip_weekend, skip_holiday, weight_mode, weekend_weight, holiday_weight, night_weight, rotation_mode, rotation_work, rotation_rest, rotation_anchor, rotation_groups` | 排班任务（=排班表）；停排策略、权重覆盖、轮转规则（含组数） |
| `staffing_periods` | `id, task_id, start_date, end_date, staffing_mode, note` | 特殊时段（旺季/检修/项目）覆盖停排策略 |
| `scenarios` | `id, name, config(JSON), created_at` | 自定义场景 |
| `slots` | `id, task_id, idx, start, "end"` | 班次时段 |
| `positions` | `id, slot_id, name, perm_id, perm_ids(JSON), only_days` | 岗位要求的权限集合；`only_days`=``/`holiday`/`weekend` 控制仅在这些日子排班 |
| `schedules` | `id, task_id, date, slot_id, position_id, person_id, cover_of`，`UNIQUE(task_id,date,position_id,person_id)` | 排班记录；`cover_of` 指向被顶班者 |
| `attendance` | `id, person_id, date, kind, reason`，`UNIQUE(person_id,date)` | 考勤记录 |
| `att_kinds` | `kind(PK), label, weight, unavailable, sort` | 考勤类型配置（运行期唯一来源） |
| `settings` | `key(PK), value` | 全局设置键值对（排班规则、口令、Webhook、备份、周末/节假日等） |
| `calendar_days` | `date(PK), kind, name, source, note` | 日历例外：`holiday/makeup/workday/weekend`；`source=preset/custom` |

**索引**（加速按日期/人员/岗位查询）：`schedules` 上 `date`、`(person_id,date)`、`(task_id,date)`、`slot_id`、`position_id`、`(date,position_id)`；`attendance` 上 `date`、`(person_id,date)`；`persons(roster_id)`、`persons(status)`、`slots(task_id)`、`positions(slot_id)`。

**说明**
- `perm_ids` 以 JSON 字符串存储（如 `[1,2,3]`）。
- `att_kinds` 是「考勤类型」的唯一运行期来源，`normal` 恒存在。
- `settings` 用于运行期可调规则（`multi_shift`：允许多班次，默认 `1`；`show_disabled`：人员列表是否显示已停用者，默认 `0`；`cover_multi_shift`：顶班允许一人一天多班，默认 `0`；`avoid_repeat_slot`：同任务不连续两天同班次，默认 `1`；`admin_token`：写操作管理员口令，默认空=不鉴权；`webhook_url`：主动推送地址，默认空=关闭；`auto_backup`：每日自动备份，默认 `1`；`backup_keep`：备份保留份数，默认 `14`；`audit_keep`：操作日志保留条数，默认 `5000`；`weekend_mode`：`sat_sun`/`alt`/`none`；`weekend_days`：周末是周几（1=周一…7=周日，默认 `6,7`）；`alt_anchor`：大小周“小周”锚点周一；`weight_by_daytype`：是否按日期加权；`weekend_weight`/`holiday_weight`：周末/节假日系数；`holiday_source_url`：在线节假日源，支持 `{year}` 占位；`night_weight`：夜班系数（默认 1.0）；`night_start`/`night_end`：夜班时段（默认 22:00/06:00）；`min_rest_hours`/`max_consecutive_days`/`max_month_shifts`/`max_month_hours`：排班约束（默认 0=不限制）；`ics_token`：ICS 订阅令牌；`backup_mirror_dir`：异地备份目录（绝对路径，默认空=关闭）；`roster_scope_enabled`：按名单授权开关，默认 `0`）。口令不会通过接口回显，只返回 `admin_token_set` 标记。**启动时会把缺失的默认键写入 `settings` 表**（`INSERT OR IGNORE`，绝不覆盖你已改动的值）。
- `persons.status` 为软删除标记；旧库在启动时由 `_migrate_persons_soft_delete` **幂等补列**（自动 `ALTER TABLE`），无需手工迁移。
- 旧库中占位的权限（`A~E`）与类别（`一类~六类`）会在启动时由 `_migrate_rename_placeholders` **幂等改名**为真实名称（消防/电工/急救/驾驶/厨师、管理岗~外包岗）；若目标名称已存在则跳过，不会产生重名。
- 考勤类型占位名 `A事/B事` 由 `_migrate_att_kind_labels` 在启动时**幂等改名**为 `事假/病假`（仅当旧名存在）。
- 数据库以 **WAL 模式**运行（`PRAGMA journal_mode=WAL`），提升多写并发；连接设 `busy_timeout=5000`、`synchronous=NORMAL`。
- 无外键约束，删除时由应用层手工级联清理。

---

## 三、API 一览

REST，JSON 收发。基址 `http://127.0.0.1:8686`。

> 设置 `admin_token` 后，写请求与**下载类接口**（`/api/backup/download`、`/api/backups/{name}`、`*/export`）需要口令：请求头 `X-Admin-Token` / `Authorization: Bearer`，或查询参数 `?token=`。健康、版本、列表与只读查询不受限。

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/meta` | 元数据：名单、权限、类别、考勤类型、**设置**等 |
| GET/POST/PUT | `/api/att_kinds` | 读取/保存考勤类型配置 |
| GET/POST/PUT | `/api/settings` | 读取/保存全局设置（`multi_shift`、`show_disabled`、`cover_multi_shift`、`avoid_repeat_slot`、`cover_window`、`lock_past`、`admin_token`、`webhook_url`、`auto_backup`、`backup_keep`、`backup_mirror_dir`、`roster_scope_enabled`；未知键报错） |
| GET | `/healthz` | 健康探针（含 DB 探测；失败返回 503） |
| POST | `/api/auth/verify` | 校验旧版访问口令（兼容脚本；正确 200，否则 401） |
| POST | `/api/login` | 用户名+密码登录，返回会话 token |
| POST | `/api/logout` | 退出登录（注销会话） |
| GET | `/api/me` | 当前身份（`mode/username/role/users/configured`） |
| POST | `/api/setup` | 首次初始化管理员（仅当无用户且无旧口令） |
| GET/POST | `/api/users` | 用户列表 / 新增用户（仅管理员） |
| GET | `/api/persons` | 全部在用人员（跨名单，用于申请选择） |
| GET/POST | `/api/requests` | 申请列表（`?status=`）/ 提交请假或换班 |
| POST | `/api/requests/{id}/approve` | 审批通过（请假写考勤 / 换班对调排班） |
| POST | `/api/requests/{id}/reject` | 审批拒绝 |
| POST | `/api/requests/{id}/cancel` | 撤销待审批申请 |
| POST | `/api/requests/{id}/revoke` | 撤销已通过申请并回滚考勤/换班（有顶班或数据已变时拒绝） |
| POST | `/api/ics/token` | 获取/生成 ICS 订阅令牌（管理员/排班员） |
| GET | `/api/tasks/{id}/calendar.ics` | 任务排班 ICS（`?token=&from=&to=`） |
| GET | `/api/persons/{id}/calendar.ics` | 个人排班 ICS |
| GET | `/api/reports/monthly` | 月度报表 xlsx（`?year=&month=`，管理员/排班员） |
| PUT/DELETE | `/api/users/{id}` | 修改角色/启停/重置密码 / 停用（仅管理员） |
| GET | `/api/calendar` | 日历（`?year=Y[&month=M]`，含每天类型/名称/来源与规则设置） |
| PUT/DELETE | `/api/calendar/{date}` | 设置某天类型 / 恢复默认 |
| POST | `/api/calendar/batch` | 批量设置（`start/end/kind/name`） |
| POST | `/api/calendar/fetch` | **在线更新节假日**（`year`、可选 `month`、`save`；多镜像回退） |
| POST | `/api/calendar/import` | 导入节假日数据（`days:[{date,name,isOffDay}]`，可按月） |
| POST | `/api/calendar/reset` | 删除预设节假日（保留公司自定义），可按月 |
| GET | `/api/calendar/export` | 导出日历 CSV（`?year=&month=`） |
| GET | `/api/version` | 版本/时区/数据库路径/进程号 |
| GET | `/api/selfcheck` | 数据一致性自检（返回 `ok/issues/checks/counts`） |
| POST | `/api/selfcheck/repair` | 一键修复悬空顶班（`cover_of` 找不到底班的孤立顶班行） |
| GET/POST | `/api/permissions` | 列出 / 新增权限 |
| PUT/DELETE | `/api/permissions/{id}` | 重命名 / 删除权限（级联清理） |
| GET | `/api/categories` | 列出类别 |
| PUT | `/api/categories/{id}` | 编辑类别 |
| GET/POST | `/api/rosters` | 列出 / 新建名单 |
| PUT/DELETE | `/api/rosters/{id}` | 重命名 / 删除名单 |
| GET | `/api/rosters/{id}/persons` | 名单下人员 |
| POST | `/api/rosters/{id}/persons/import` | **批量导入人员**（请求体为 xlsx/xls/ods/csv 原始字节） |
| GET | `/api/templates/persons.csv` | 下载人员导入模板（CSV，带 BOM） |
| GET | `/api/rosters/{id}/persons/export` | **导出人员名单**（xlsx） |
| POST | `/api/persons` | 新建人员 |
| PUT/DELETE | `/api/persons/{id}` | 编辑 / **停用**人员（软删除，保留历史） |
| POST | `/api/persons/{id}/restore` | **恢复**已停用人员 |
| GET/POST | `/api/tasks` | 列出 / 新建任务 |
| GET/PUT/DELETE | `/api/tasks/{id}` | 读取 / 编辑 / 删除任务（含停排、权重、轮转 `rotation_*` 字段） |
| GET/POST | `/api/tasks/{id}/periods` | 特殊时段列表 / 新增（`start/end/staffing_mode/note`） |
| POST | `/api/tasks/{id}/boost` | **自动生成加强岗**（`scope=holiday/weekend`、`count`、`name`；重复跳过） |
| DELETE | `/api/periods/{id}` | 删除特殊时段 |
| POST | `/api/tasks/{id}/generate` | 自动排班（可带 `start_date` 增量重排；`dry_run=true` 仅预览停排） |
| GET/POST | `/api/scenarios` | 场景库（12 种内置 + 自定义）；POST 保存自定义场景 |
| DELETE | `/api/scenarios/{id}` | 删除自定义场景 |
| POST | `/api/scenario` | **一键应用场景**（`admin_double` / `admin_single` / `admin_alt` / `statutory_only` / `always_3shift` / `always_2shift` / `always_day` / `rotate_4_3` / `rotate_1_2` / `peak_season` / `holiday_boost` / `project_temp`） |
| GET | `/api/tasks/{id}/schedule` | 读取某月排班（含考勤标记） |
| GET | `/api/tasks/{id}/on-duty` | **Webhook：当前时刻在岗人员**（支持 `?at=YYYY-MM-DDTHH:MM` 指定时间） |
| GET | `/webhook/tasks/{id}/on-duty` | 同上（对外集成别名） |
| PUT | `/api/schedule/assign` | 手工指派/调整 |
| GET/POST/DELETE | `/api/attendance` | 列出 / 录入 / 删除考勤 |
| POST | `/api/attendance/range` | 起止日期批量录入 |
| GET | `/api/cover/suggest` | 顶班候选与建议 |
| POST | `/api/cover` | 应用顶班 |
| DELETE | `/api/cover` | 撤销顶班 |
| GET | `/api/stats` | 统计（按排班表分区；`?year=Y&month=M`，`month` 省略=整年，`year=0`=历年） |
| GET | `/api/stats/detail` | 统计明细（`?person_id=P&year=Y&month=M`） |
| GET | `/api/stats/export` | **导出统计**（xlsx；`?year=Y&month=M`，同 `/api/stats` 语义） |
| GET | `/api/tasks/{id}/schedule/export` | **导出排班表**（xlsx；`?year=Y&month=M`） |
| GET | `/api/backup/download` | **下载数据库快照**（`VACUUM INTO` 一致性备份，`data.db`） |
| POST | `/api/backup/run` | **立即备份**到 `backups/`（返回文件名） |
| POST | `/api/backup/verify` | 校验本地/异地备份完整性（`PRAGMA integrity_check`） |
| GET | `/api/backups` | 备份列表（文件名/大小/修改时间） |
| GET | `/api/backups/{name}` | 下载指定备份文件 |
| POST | `/api/webhook/test` | 发送测试推送（返回 `platform/status/detail`；平台错误码会以 502 报错） |
| GET | `/api/webhook/logs` | 最近推送记录（`?limit=10`） |
| POST | `/api/backup/restore` | **用指定备份还原**（需 `{name, confirm_name}` + `X-Reauth-Token`；先自动备份当前数据） |
| GET | `/api/export/full` | **导出全部数据**（JSON，含所有表，不含管理员口令） |
| GET | `/api/scenario/history` | 场景应用历史（`?limit=5`） |
| POST | `/api/scenario/revert` | **撤销上次场景应用**（恢复周末规则/系数与各表停排/轮转） |
| GET | `/api/audit` | 操作记录（`?limit=20`，含动作/详情/增删改计数/是否已撤销） |
| POST | `/api/audit/undo` | **撤销**最近一次操作（可传 `{"id":N}` 指定） |

### Webhook：当前在岗人员

按「当前时间」匹配该任务的班次时段（`start <= now < end`），返回各岗位实际在岗人员（含顶班）。

```bash
curl "http://<host>:30086/webhook/tasks/2/on-duty"
curl "http://<host>:30086/webhook/tasks/2/on-duty?at=2026-10-19T02:00"   # 指定时间
```

```json
{
  "task_id": 2, "task_name": "总值班室 24 小时值守",
  "now": "2026-10-19T02:00", "date": "2026-10-19", "time": "02:00",
  "slot": { "slot_id": 4, "start": "00:00", "end": "08:00" },
  "slots": [ { "slot_id": 4, "start": "00:00", "end": "08:00" } ],
  "on_duty_count": 2,
  "on_duty": [
    { "slot": "00:00-08:00", "position_name": "值班长", "person_id": 33,
      "name": "吴建华", "code": "XF2023009",
      "is_cover": true, "covered_for": "周雅琴", "covered_for_code": "XF2023008",
      "base_name": "周雅琴", "base_code": "XF2023008",
      "kind": "normal", "kind_label": "正常", "absent": false, "vacant": false },
    { "slot": "00:00-08:00", "position_name": "值守员", "person_id": 42,
      "name": "曹雨欣", "code": "XF2023022",
      "is_cover": false, "covered_for": null, "covered_for_code": null,
      "base_name": "曹雨欣", "base_code": "XF2023022",
      "kind": "normal", "kind_label": "正常", "absent": false, "vacant": false }
  ]
}
```

- `code` / `base_code` / `covered_for_code` 为**工号**（人员 `code` 字段）
- `on_duty_count` 只统计**真正在岗**的人（排除空岗 `vacant` 和不在岗 `absent`）
- 若当前时间不在任何班次内 → `slots: []`、`on_duty: []`、`on_duty_count: 0`
- 该接口无鉴权，建议仅在局域网内暴露


### 人员批量导入

人员页工具栏 →「导入 Excel」，选择 `.xlsx` / `.xls` / `.ods` / `.csv` 文件即可。

| 列（表头，自动匹配） | 说明 |
|---|---|
| 姓名 | **必填**；为空的行会跳过 |
| 工号 | 名单内重复则跳过该行并提示 |
| 电话 | 原样保存 |
| 类别 | 按名称匹配类别；不存在则留空并警告 |
| 权限 | 多个权限用 `、，,;；/` 或空格分隔；未知权限忽略并警告 |
| 首选权限 | 按名称匹配 |
| 备注 | 原样保存 |

接口：`POST /api/rosters/{id}/persons/import`，请求体为文件原始字节（非 multipart）。
后端按文件头自动判定格式（`PK` → xlsx/ods，`D0CF11E0` → xls，其余按 CSV/TSV，UTF-8 或 GBK 自动识别）。

返回：

```json
{ "imported": 3, "skipped": 2,
  "warnings": ["第5行：类别「不存在类别」不存在，已留空", "第6行：工号 XF9001 已存在，跳过"] }
```


---

## 四、运行与打包

> 后端已由 Python 全量重写为 Rust（2026-10），前端（`static/`）未改动。以下为 Rust 版运行方式。

### 方式一：服务端（局域网 / k3s）

```bash
cd rust
cargo run --release -p workday-server          # 默认 127.0.0.1:8686
# 或指定：
WORKDAY_HOST=0.0.0.0 WORKDAY_PORT=8686 \
WORKDAY_DB=/var/lib/schedule-web/data.db \
WORKDAY_STATIC=$PWD/../static \
cargo run --release -p workday-server
```

访问 `http://127.0.0.1:8686`。

### 方式二：部署到 k3s（滚动升级，不停服）

```bash
./deploy_rust.sh          # 构建 musl 全静态二进制 -> 发布 -> 滚动升级
```

- 产物发布到 `/home/chaoyue/workday-rs/`（`workday-server` + `static/`）
- 通过 hostPath 挂载进 Pod（单节点方案，无需推送镜像）
- 正式出镜像：`docker build -f deploy/rust/Dockerfile -t workday-rs:0.1.0 .`（`FROM scratch` + 静态二进制）
- 回滚：重新 `git checkout` 旧版本后 `./deploy_rust.sh`

### 方式三：桌面客户端（Tauri 外壳 + 内嵌服务）

```bash
./run_desktop.sh          # 首次会编译约 5 分钟
```

- 同一进程内嵌 axum（`127.0.0.1:8686`）+ Tauri 窗口加载该地址，**前端零改动**
- 无 GPU / 虚拟机环境已内置兼容默认（`WEBKIT_DISABLE_COMPOSITING_MODE=1`、
  `LIBGL_ALWAYS_SOFTWARE=1`、`GDK_BACKEND=x11`），启动时自重启注入，可被环境变量覆盖
- `WORKDAY_HEADLESS=1 ./run_desktop.sh` 只跑内嵌服务不开窗（CI 用）
- 打包安装包需 `cargo tauri build` 且 `bundle.active: true`（当前为 false）

## 五、测试

Rust 后端与 Python 版做了**逐字段对拍**，脚本在 `~/workday-e2e/`（持久目录）：

```bash
# 1) 读端点对拍（同一数据，Python 与 Rust 各起一端口）
python3 ~/workday-e2e/diff_api.py http://127.0.0.1:8897 http://127.0.0.1:8898 2 2026 2026-10-19
# 2) 写端点对拍（建名单/人员/任务/生成排班/指派/考勤/顶班/统计/自检/删除）
python3 ~/workday-e2e/write_diff.py http://127.0.0.1:8897 http://127.0.0.1:8898
# 3) 语义与错误路径对拍（规则开关、参数校验、状态码、软删除恢复）
python3 ~/workday-e2e/semantics_diff.py http://127.0.0.1:8897 http://127.0.0.1:8898
# 4) 浏览器行为回归（39 项：日历/分页/搜索/考勤/统计明细/主题/移动端）
BASE=http://127.0.0.1:30086 node ~/workday-e2e/regress.js
# 5) 导出/备份/gzip 回归（7 项）
BASE=http://127.0.0.1:30086 node ~/workday-e2e/p1_check.js
# 6) 口令/Webhook/备份/审计撤销回归（13 项，建议对数据库副本跑）
BASE=http://127.0.0.1:8927 node ~/workday-e2e/p2_check.js
# 7) 拖拽调班回归（6 项，建议对数据库副本跑）
BASE=http://127.0.0.1:8939 node ~/workday-e2e/drag_check.js
# 8) 节假日/周末/加权/在线更新回归（11 项，建议对数据库副本跑）
BASE=http://127.0.0.1:8955 node ~/workday-e2e/holiday_ui.js
# 9) 排班场景/停排/生成预览/权重回归（16 项，建议对数据库副本跑）
BASE=http://127.0.0.1:8959 node ~/workday-e2e/scenario_ui.js
# 10) 日历页（可视化编辑/批量/规则）回归（10 项）
BASE=http://127.0.0.1:8970 node ~/workday-e2e/calendar_ui.js
# 11) 轮转/特殊时段/加强岗自动生成/自定义场景回归（12 项）
BASE=http://127.0.0.1:8969 node ~/workday-e2e/phase23_ui.js
# 12) 快速开始向导 + 常用/全部 + 高级折叠回归（12 项）
BASE=http://127.0.0.1:8986 node ~/workday-e2e/wizard_ui.js
# 13) 多用户/角色/只读/审计操作人回归（14 项，需放在最后跑）
BASE=http://127.0.0.1:8999 node ~/workday-e2e/auth_ui.js
# 14) 请假/换班审批 + ICS + 月报回归（9 项）
BASE=http://127.0.0.1:9041 node ~/workday-e2e/requests_ui.js
# 14) 运维增强回归（12 项：推送记录、还原确认、导出、场景撤销、图表、移动端日历）
BASE=http://127.0.0.1:9014 node ~/workday-e2e/ops_ui.js
```

- **Rust 测试（共 78 项）**：`cd rust && cargo test -p workday-core -p workday-server`
  - 单元测试 42：时间/重叠/权限/生成/增量/顶班/冲突/备份/审计撤销/日历规则/停排策略/轮转/特殊时段/加强岗/班次轮换
  - 场景矩阵 7：停排模式、四班三运转覆盖与连续班次、固定班别、加强岗/特殊时段、人手不足、请假排除、加权公平
  - 算法边界 11：闰年/月边界、调休上班、多班次开关、不连续同班次、权限过滤、特殊时段优先级、重复生成一致性、日期加权、停用人员、岗位不足、单人轮转
  - 数据完整性 5：自检干净库、注入腐败检出、悬空顶班修复、删除任务级联、全量导出无口令
  - 备份还原 1：备份→改数据→还原→损坏备份拒绝
  - HTTP 契约 1：健康/404/参数校验/鉴权/下载保护/还原二次确认/Webhook 合并/限速/申请与报表权限
  - 排班约束 5：最小休息、最大连续、月班次/工时上限、手工指派约束
  - 申请/ICS/月报 4：请假写考勤、换班对调、撤销拒绝、ICS 与 xlsx 结构
- 对拍结果：读 16 + 写 19 + 语义 36 = **71 项 0 差异**；浏览器回归 **39 + 7 + 13 + 7 + 6 + 9 + 10 + 12 + 16 + 12 + 12 + 5 + 12 + 14 = 174 项全过**。

> 需要 Python 版做对照时：`git checkout HEAD -- server.py scheduler.py db.py` 即可临时恢复。

## 六、数据安全与备份

### 方式四：桌面安装包（deb / AppImage）

```bash
./package_desktop.sh          # 生成 deb 与 AppImage，约 3~5 分钟
# 产物：
#   rust/target/release/bundle/deb/WorkdaySchedule_0.1.0_amd64.deb
#   rust/target/release/bundle/appimage/WorkdaySchedule_0.1.0_amd64.AppImage
```

- 安装：`sudo dpkg -i WorkdaySchedule_0.1.0_amd64.deb`，或直接 `chmod +x *.AppImage && ./WorkdaySchedule_*.AppImage`。
- 前端资源在编译期**内嵌进二进制**，运行时释放到临时目录，因此单文件即可运行，无需额外拷贝 `static/`。
- 仅运行内嵌服务不开窗口：`WORKDAY_HEADLESS=1 WorkdaySchedule_*.AppImage`。

### 结论：权限等配置数据均在数据库（`data.db`）中，重启/升级不会丢失

| 页面 | 落库表 | 接口 |
|---|---|---|
| 权限列表 | `permissions` | GET/POST/PUT/DELETE `/api/permissions` |
| 人员类别与默认权限 | `categories` | GET `/api/categories`、PUT `/api/categories/{id}` |
| 考勤类型 | `att_kinds` | GET/POST/PUT `/api/att_kinds` |
| 排班规则（允许多班次） | `settings` | GET/POST/PUT `/api/settings` |

**为什么不丢**
1. 每次请求实时查表，不存在「只改前端内存」。
2. 启动 `init_db()` 使用 `CREATE TABLE IF NOT EXISTS`，且种子数据**仅在表为空时**写入 → 重启/升级不覆盖已有配置。
3. 写入即 `commit()`，SQLite 事务保证落盘。

**注意事项**
1. **数据库文件位置**：由 `WORKDAY_DB` 决定；未设置时读**可执行文件同目录** `data.db`
   （k3s 中固定为 `/data/data.db`）。**迁移时务必把 `data.db` 一起拷贝**，
   否则目标机会新建空库（默认 消防/电工/急救/驾驶/厨师）。
3. 边界：若把所有权限删光，下次启动会因表为空**重新写入默认权限（消防/电工/急救/驾驶/厨师）**。
4. 目前无自动备份/导出功能，建议**定期手工备份 `data.db`**。

**备份建议**：停止服务后直接复制 `data.db`（如 `cp data.db data.db.bak`）即可。

### 配置看起来「重启就丢了」怎么办

配置本身是**持久化**的（存在 `data.db` 里）。若重启后配置变了，几乎都是**读到了另一个 `data.db`**：

1. **看启动日志 / 设置页**：启动时会打印 `数据文件: /绝对路径/data.db`；「设置」页底部也有「数据文件」卡片显示当前库路径。
   - 若该路径**每次启动都不一样**，或每次都提示「首次创建」，就说明程序位置/运行目录在变。
2. **不同启动方式可能用不同的库**：
   - 本地 `cargo run` → 可执行文件同目录 `data.db`
   - 显式 `WORKDAY_DB=/path/data.db` → 用指定的库
   - 桌面客户端 → 同目录 `data.db`（或 `WORKDAY_DB`）
   - 从**不同位置/方式**启动会各用各的库 → 配置看起来「丢了」。**固定同一处启动并固定 `WORKDAY_DB`** 即可。
3. 换新版本时，**把旧的 `data.db` 一起带过去**（放到程序同目录）。
4. 不要把程序放在重启会被清空的目录（如某些临时目录）。

---

## 七、目录结构

```
work_day/
├── rust/                        # 后端 + 桌面客户端（全部 Rust）
│   ├── Cargo.toml               # workspace
│   └── crates/
│       ├── core/                # db/api/scheduler/handlers/backup/audit/push/calendar + assets/holidays-*.json
│       ├── server/              # lib.rs（axum 路由）+ main.rs
│       └── desktop/             # Tauri 外壳 + 内嵌服务
├── static/                      # 前端（未改动）
│   ├── index.html
│   ├── app.js
│   └── style.css
├── deploy/
│   ├── rust/Dockerfile          # FROM scratch 镜像（静态二进制）
│   └── k3s/app-rs.yaml          # Rust 版 Deployment
├── deploy_rust.sh               # 一键构建并滚动部署到 k3s
├── run_desktop.sh               # 启动桌面客户端
├── package_desktop.sh           # 构建 deb / AppImage 安装包
├── ci.sh                        # 本地一键校验（单测 + 构建 + 语法）
├── .github/workflows/ci.yml     # CI
├── data.db                      # 运行期数据库（.gitignore）
└── README.md
```

## 演示模式（仅展示，正式上线请关闭）

`static/app.js` 顶部有三个常量：

```js
const DEMO_USERNAME = 'admin';               // 登录框预填用户名
const DEMO_PASSWORD = 'Wk@2026#D3m0!xQ';     // 登录框预填密码（需与后端用户一致）
const DEMO_AUTO_LOGIN = false;               // true=打开页面自动登录（会跳过只读演示）
const DEMO_SHOW_HINT = true;                 // 登录框显示“演示账号已预填”
```

正式上线：把 `DEMO_PASSWORD` 置空、`DEMO_SHOW_HINT` 设为 `false`，并在「设置 → 用户管理」修改账号密码。
**注意：写死在前端的口令任何人查看源码都能看到，只能用于演示环境。**

## 附：环境变量

| 变量 | 默认 | 说明 |
|---|---|---|
| `WORKDAY_PORT` | `8686` | 监听端口 |
| `WORKDAY_HOST` | `127.0.0.1` | 监听地址（k3s 中为 `0.0.0.0`） |
| `WORKDAY_DB` | 可执行文件同目录 `data.db` | SQLite 路径（k3s 中为 `/data/data.db`） |
| `WORKDAY_STATIC` | 可执行文件同目录 `static` | 前端静态资源目录 |
| `TZ` | `Asia/Shanghai` | 时区（内置 tzdb，不依赖系统 zoneinfo；用于「今天」、历史锁定、备份文件日期、审计时间等） |
| `WORKDAY_HEADLESS` | 未设置 | 桌面端设为 `1` 时只跑内嵌服务，不开窗口 |
| `WEBKIT_DISABLE_COMPOSITING_MODE` | `1`（桌面端内置） | 无 GPU 环境兼容，可覆盖 |
| `LIBGL_ALWAYS_SOFTWARE` | `1`（桌面端内置） | 强制软件渲染，可覆盖 |
| `GDK_BACKEND` | `x11`（桌面端内置） | 强制 X11 后端，可覆盖 |

## 八、适用团队规模与扩展性

### 8.1 推荐团队规模

**最适合 10–50 人的团队**（单个部署实例）。50–100 人仍很流畅；**100–200 人**是「能用但开始有感知延迟」的区间；**200 人以上**建议优化或按需拆分。

当前测试数据为 16 人 / 2 个排班表，远低于实用瓶颈。

### 8.2 瓶颈分析

**1. 数据量**
- 排班行数 ≈ 人数 × 当月天数（每人每天最多一班）。
- 实测：16 人 → ~311 行/月。推算：50 人 ~1000 行/月（~1.2 万行/年）、100 人 ~2000 行/月（~2.4 万行/年）、200 人 ~5000 行/月（~6 万行/年）。
- SQLite 单文件能轻松承载百万行，**存储本身不是限制**。

**2. 后端算法**
- `generate_month` 按天贪心计算（天数 × 岗位 × 候选人数），100 人一个月约万级比较，毫秒级。
- `year_scores`/`get_stats` 在内存中聚合当年排班与考勤数据，百人级别的数据量很小。

**3. 曾经的瓶颈：全部年份统计 + 前端整表渲染（已优化）**
- `get_stats` 为每个 **（排班表 × 人员）** 组合生成一行（各考勤类型计数 + `总班次` + `总分数`）。
- **已优化**：移除了每行的 `scores` 明细数组（前端从不使用），响应体积大幅下降（16 人测试库 `全部年份` JSON ≈ 3KB）；前端统计改为**分组懒渲染**——行数 > 300 时默认折叠，分组明细**首次展开时才插入 DOM**（实测 320 行时首屏 DOM 内明细行数 = 0）。
- 剩余影响：选择「全部年份」且分组被**全部展开**后，仍是整组渲染，暂无虚拟滚动。

**4. 并发能力**
- 单进程 `ThreadingHTTPServer`，每次请求新建 SQLite 连接（无连接池），静态资源 `Cache-Control: no-store`。
- SQLite 已启用 **WAL**（`journal_mode=WAL`）并设 `busy_timeout=5000`、`synchronous=NORMAL`，多写并发与抗锁能力显著改善。
- 系统无登录/权限分级与并发编辑冲突检测（采用后写覆盖）。
- **推荐**：同时在线编辑 **2–5 人** 没问题；适合作为「少数人共用的本地后台工具」，不适合作为高并发 Web 服务。

**5. 前端渲染规模**
- 单页应用，名单、人员、排班网格、统计均为整表渲染，**无虚拟滚动**；其中**统计已支持分组懒渲染**（大表默认折叠、按需插入），其余列表在数百行时 DOM 仍会变重。

### 8.3 分档建议

| 团队规模（总人数） | 体验 | 建议 |
|---|---|---|
| ≤ 50 人 | ✅ 最合适 | 充分发挥多权限、多班次、公平性等复杂规则优势 |
| 50–100 人 | ✅ 流畅 | 建议统计默认按年查看，避免选择「全部年份」 |
| 100–200 人 | ⚠️ 可用 | 全部年份统计 + 整表渲染会有延迟；并发保存需谨慎 |
| > 200 人 | ❌ 不推荐 | 建议优化或改用其他方案 |

> 注：总人数指该部署下所有名单的总人数（多个排班表/任务会累加统计行数）。

### 8.4 优化落地情况

**本版已实施**：

| 优化点 | 说明 |
|---|---|
| 统计移除 `scores` 明细数组 | 响应体积大幅下降；前端本就不使用该字段（**API 变更**） |
| 统计分组懒渲染 | 行数 > 300 默认折叠，展开时才把该组明细插入 DOM |
| SQLite 启用 WAL | `journal_mode=WAL` + `busy_timeout=5000` + `synchronous=NORMAL` |
| 关键字段加索引 | `schedules`/`attendance`/`persons`/`slots`/`positions` 共 11 个索引 |
| 消除接口 N+1 查询 | `/api/tasks` 批量聚合；`/api/attendance` 预载权限字典 + JOIN 人员/名单 |

**后续可选（按性价比）**：

| 顺序 | 优化点 | 效果 | 复杂度 |
|---|---|---|---|
| 1 | 统计分页 / 虚拟滚动 | ★★★★☆（超大数据集） | 中 |
| 2 | 切换到 WSGI/ASGI + 连接池 | ★★★☆☆（并发稳定性） | 中 |
| 3 | 连接复用 / 结果缓存 | ★★☆☆☆ | 中 |

---


排班算法实现分析（核心：按日贪心 + 多维排序 + “先难后易”岗位处理）

1. 概览
- 入口：generate_month(task_id, year, month)（覆盖该月该任务的排班，先 DELETE 再重排）
- 每天：_generate_day(...) 执行贪心分配
- 公平性依赖：gen_count（本月已排次数）、slot_count（每人各时段已排次数）、year_scores（年度累计权重）、偏好匹配（preferred_perm_id==position.perm_id）、岗位“权限可选人数”优先

2. 核心数据准备（每天）
- yslots = _yesterday_slots(task,date-1) → 昨天同任务各人的班次（用于“不得连续两天同班次”硬约束）
- scores = year_scores(year) → 每人年度各考勤类型计数和 total（权重累计）
- busy_today = 当天全库已有排班的 person_id（跨任务“每人每天最多一班”）
- available = 名单中非不在岗（attendance.kind 在 att_kinds 中 unavailable=True 则不排）
- assigned = 当天本任务已分配的 person_id
- gen_count / slot_count 由保留段预填（整月重排=0；增量重排=start_date 之前的已排）

3. 时段均衡（替代旧的 rotation_rank）
- 次键用 slot_count[(pid, sid)]：优先把该人排到“他做得最少”的时段
- 目标：同一人在各时段间尽量均分（避免某人总上夜班、有人从不上早班）

4. 合格条件 eligible(p, sid, pos)
- 权限不符：_perm_ok → 岗位 perm_id 为空放行，否则人员 perm_ids 必须包含
- 同任务一人一天一岗：pid in assigned 或 昨天同班次 yslots.get(pid)==sid → False
- 多班次开启：跨任务仅“时间重叠”才拦截；关闭：当天全库已有排班即拦截

5. 候选排序键 key(p, sid, pos)（tuple，越小越优先）
- gen_count[p.id]（本月已排次数）→ 主键：人人均分
- slot_count[(p.id, sid)]（本时段已排次数）→ 次键：时段均衡
- match：preferred_perm_id==position.perm_id ? 0 : 1（首选权限匹配）
- person_total(scores, p.id)（年度总分）→ 跨月公平
- p.id（稳定破平）

6. 岗位处理顺序（“先难后易” + 缺人轮换）
- jobs = [(n, sid, pos)]，n = sum(1 for p in available if _perm_ok(p,pos))（**按权限**的稀缺度）
- jobs.sort(key=(n, slot_prio[sid], sid))：权限可选人数最少的最先分配；相同则按“随日期轮换”的时段优先序 slot_prio
- 用意：① 优先满足“稀缺权限”岗位，避免被普通岗位抢占唯一合格人选；② 人手不足时“空档时段”逐日轮换，所有时段长期都有覆盖

7. 单岗位分配
- cands = sorted(eligible, key=key) → 取 cands[0] 分配
- assigned.add(pid)、gen_count[pid]+=1、slot_count[(pid,sid)]+=1、写入 schedules（cover_of=None）
- 若 cands 为空 → 记录 warning（“XX XX:XX-XX 岗位「Y」无人可排”）

8. 顶班（简述）
- suggest_covers：名单内具备权限、非不在岗；计算 busy（当天全库是否有排班）、risky（昨天是否上过同一 slot）；eligible = not busy and not risky；若有 eligible，选 (total, person_id) 最小者标 suggested；排序（suggested→eligible→total→id）
- apply_cover：找到岗位原排班（cover_of IS NULL），校验不在岗/权限/跨任务拦截（跨任务若已有排班报错），同任务内允许当天已排人员 → 删除该人当日同任务排班再插入新顶班行（cover_of=base_pid）

9. 公平性要点
- 本月均分（gen_count 主键）+ 时段均衡（slot_count 次键）+ 年度权重均衡（year_scores total）
- 候选集是“全体可用人员”（不是“曾经排过的人”）
- 岗位按“权限可选人数”升序（先难后易）+ 同稀缺度按日期轮换，减少“卡死”与“固定空岗”

核心一句话：逐日、按岗位“权限稀缺度”排序（同稀缺度按日期轮换时段优先序）、再按多维公平键（本月次数→本时段次数→偏好→年度分→id）选人；强约束（权限、不在岗、同任务一人一天一岗、连续两天同班次）优先，软偏好（首选权限、时段均衡）其次。
