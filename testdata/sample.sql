-- 用户订单统计（示例：按 Ctrl+F 一键格式化）
select u.name,count(o.id) as orders,sum(o.amount) as total
from users u
left join orders o on u.id=o.user_id and o.status in ('paid','shipped')
where u.created_at>='2026-01-01' and u.vip=true
group by u.name,u.id
having count(o.id)>0
order by total desc
limit 20;

insert into audit_log(user_id,action,ts) values
(1,'login','2026-08-21 10:00:00'),
(2,'logout','2026-08-21 10:05:00');

/* 多行注释
   保留原样 */
select coalesce(a.amount,0) as amt -- 空值兜底
from (select id, amount from payments where amount>-100) a;
