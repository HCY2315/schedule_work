# 初始数据（seed）

- 文件：`workday-seed.db`（SQLite 单文件，`VACUUM INTO` 一致性快照）
- 内容：名单/人员/任务/排班/考勤/日历/场景等（截至导出时）
- **管理员口令已清空**（`admin_token=''`），且不包含用户；首次启动进入「待初始化」，页面顶部点「创建管理员」即可。
- 如果这份 seed 是从已启用多用户的库导出，请先删除 `users`/`sessions`，或使用导出时的管理员账号登录。

## 使用方式

部署前把它放到宿主机数据目录（容器内 `/data/data.db` 的挂载源）：

```bash
sudo cp deploy/seed/workday-seed.db /var/lib/schedule-web/data.db
sudo chown root:root /var/lib/schedule-web/data.db
# 若已有 Pod 在运行，先缩容/删除让其重新挂载
kubectl -n schedule rollout restart deploy/schedule-web
```

或直接拷进运行中的 Pod：

```bash
kubectl -n schedule cp deploy/seed/workday-seed.db <pod>:/data/data.db
kubectl -n schedule rollout restart deploy/schedule-web
```

## ⚠️ 隐私提醒

该文件包含**真实人员姓名、工号、电话**等个人信息。若 GitHub 仓库是公开的，请勿直接提交；
建议：仓库设为 Private，或先把人员信息脱敏（姓名改为"张三/李四"、电话清空）再保存。
