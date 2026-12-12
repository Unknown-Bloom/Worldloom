import type {
  AgentState,
  Beat,
  Chapter,
  Entity,
  Fact,
  Hook,
  ImportPreview,
  ImportReport,
  Issue,
  LogLine,
  PmMessage,
  Relation,
  Settings,
  StyleMetrics,
  World,
  WorldDetail
} from '../types';

const now = Date.now();
const ago = (min: number): string => new Date(now - min * 60000).toISOString();

function words(text: string): number {
  return text.replace(/\s/g, '').length;
}

/* ------------------------------------------------------------------ */
/* 记忆之城 · 已导入 12 章                                             */
/* ------------------------------------------------------------------ */

const memoryBodies: Record<number, { title: string; body: string }> = {
  1: {
    title: '第一章 铜钱',
    body: `雨落在记忆之城的青石板上，声音像有人在很远的地方数钱。

林昭把伞压低，穿过南市的灯影。他的铺子夹在一间当铺和一间药铺之间，门楣上没有招牌，只在门框左侧钉了半枚铜钱，风一吹，铜钱撞着木头，发出很轻的一声。

这是记忆贩子的规矩：铜钱朝上，今日开门；铜钱朝下，不接生客。

他推门进去，屋里比外面更暗。柜台上摆着七只小瓷瓶，每只瓶口封着蜡，蜡上写着年份。七岁，十一岁，十九岁。有人愿意把某一年卖掉，换三个月不挨饿的日子。也有人愿意买，买别人活过的黄昏，买一场没赶上的葬礼。

林昭靠这个过活。他不算最有名的贩子，但他是最准的那个——他尝得出记忆里的谎。

“老板。”门口有人收伞。

来人是个穿灰呢外套的女人，帽檐压得很低，露出一截很白的下巴。她把一只信封放在柜台上，信封没有署名，只在封口处压了一枚印记：一只闭着的眼。

林昭没有立刻去碰。他先看了看那枚印记，又看了看女人的手。她的指甲修得很整齐，虎口没有茧，可袖口沾着一点陈年的灰——那是档案馆地下三层才有的灰。

“这是什么？”他问。

“你七岁那年，三个月的记忆。”女人说，“有人替你卖了。我来告诉你价钱。”

屋里静下来。铜钱在门外又响了一声。

林昭笑了一下，那笑没有到眼睛里。“我七岁那年没什么可卖的。我娘死在那年冬天，之后的事我全记得。”

“你记得的是别人给你留的那部分。”女人把信封往前推了推，“剩下的，在我这儿。”

他没有接。他伸手去拿柜台下的灯，火苗跳了一下，照见信封背面还有一行小字，被雨洇开了一半：

——不要相信第一个告诉你死讯的人。

“谁的死讯？”

女人已经转身。门帘一晃，雨声涌进来又退下去。

林昭站在原地，听见自己的心跳。他忽然想起一个很荒唐的细节：他确实记不清母亲下葬那天，自己站在哪一边。他一直以为那是年纪小，记不牢。

原来不是。

他伸手，把半枚铜钱从门框上取了下来。铜钱落进掌心，凉得像一块从很深的水里捞出来的石头。`
  },
  2: {
    title: '第二章 夜班',
    body: `北仓档案馆在城的西北角，白天不开放，夜里只亮三层的一排小窗。

林昭到的时候，沈砚正坐在传达室里煮茶。老式的电炉丝烧得发红，铁壶嘴冒出的白气在灯下散开。沈砚五十上下，头发梳得很齐，制服最上面那颗扣子永远扣着。

“查档要批条。”沈砚头也不抬。

“我不查档。”林昭把一包烟放在桌上，“我来问个人。今晚有没有一个戴灰呢帽的女人进来过？”

沈砚这才抬眼。他看了林昭一会儿，把茶倒进两只杯子，推过去一杯。“档案馆不认帽子，只认脚印。你鞋上带泥，是从南市走来的；你袖口有蜡，是刚封过瓶子。林老板，你今晚不像来问人的，像来偷东西的。”

“我七岁那年的档，还在不在？”

铁壶忽然响了。

沈砚伸手把火关小，动作很慢。他说：“地下三层，一九九八年前的都封了。你娘的名字我认得，林素。她的档，三年前被人调走过一次，调档的单子……丢了。”

“谁调的？”

“单子上写的是我。”沈砚端起茶，吹了吹，“可那晚我在医院陪我女人生孩子。你说怪不怪。”

林昭盯着他。老人喝茶的样子很稳，稳得像是排练过很多遍。

窗外有车灯扫过，玻璃上晃了一下。沈砚放下杯子，忽然压低声音：“你走吧。今晚别从正门出去，走西边的运煤道。有人已经知道你手里有半枚铜钱了。”

“你怎么知道我有？”

沈砚没有回答。他重新扣好最上面那颗扣子，像是把什么话也一并扣了进去。`
  },
  3: {
    title: '第三章 剧场',
    body: `回声剧场在旧城最热闹的那条街上，门脸却小得可怜，只容两个人并排进去。台上不演戏，只放记忆——把一段别人活过的日子，投在幕布上给买票的人看。

白露是这里的老板。她四十岁，爱穿墨绿色的裙子，说话时总把尾音拖长半拍，像一句没唱完的戏。

“林老板稀客。”她靠在二楼栏杆上，手里转着一枚筹码，“今晚放的是三十年前那场大火。你要看吗？前排还有位子。”

“我不看别人的。”林昭说，“我来问，谁把我的记忆卖给了你。”

白露笑了。她走下楼梯，鞋跟敲在木头上，一声一声。“你凭什么觉得在我这儿？”

“信封上的眼，是你剧场幕布上的那只。”林昭把信封放在她面前，“全城只有你把眼睛绣在帘子上。”

白露没有否认。她伸手替他理了理被雨打湿的衣领，指尖很凉。“有人托我转交，付了三倍的钱，只要求让你自己找上门来。林昭，你知不知道，你娘当年也是这么找上我的？”

“我娘？”

“她卖的不是记忆。”白露收回手，“她卖的是一个名字。从那天起，你就不叫林昭了。”

台上忽然亮起来。幕布上是一片火，火里有人影在跑。观众席里有人低声惊呼。

林昭没有回头。他听见白露在他耳边说：“白露问你多大，你说自己刚满二十。可我认识的那个孩子，今年该二十七了。”

他猛地转向她。

白露已经在笑，笑得像早就等着他问这一句。`
  },
  4: {
    title: '第四章 封条',
    body: `档案馆的地下三层要过三道门，最后一道贴着封条，纸已经黄了，字却还清楚：一九九八，勿启。

林昭站在门前，听见身后有脚步。他没有回头，只把半枚铜钱捏在指间。

“我劝你别撕。”沈砚的声音从黑暗里传来，“撕了，就再也贴不回去。”

“你早知道我娘的事。”

“我知道的比你多，也比你想的少。”沈砚走过来，抬手摸了摸封条，“这上面有我师父的印。他死前交代过，谁动这扇门，谁就得替里面的人把话说完。”

“里面是谁？”

沈砚沉默了很久。

“你娘。”他说，“还有另一个你。”

那天夜里，沈砚在城门口上了车。他说不再回来，临走前把一串钥匙塞进林昭手里，钥匙是温的，带着他掌心的汗。车开走后，林昭在原地站了很久，直到雨把钥匙淋凉。`
  },
  5: {
    title: '第五章 卖花的女孩',
    body: `阿绫在南市口卖花，十二三岁，篮子里永远只有一种花，白色的，叫不出名字。

林昭每天路过都买一枝。起初是可怜她，后来是因为他发现，这女孩记得每一个买花人的脸，记得比档案馆还牢。

“今天不买吗？”阿绫仰头看他。

“问你个事。”林昭蹲下来，“你见过一个戴灰呢帽的女人吗？下巴很白。”

阿绫想了想，摇头。“我什么都不知道。”她说得很快，快得不像真不知道。

林昭没有追问。他从篮子里拿了三枝花，把钱放在她手心。女孩攥着钱，忽然小声说：“你娘以前也来买花。她总说，花比人记得久。”

他手一顿。

“你娘让你别去码头。”阿绫又说，然后立刻捂住嘴，像说漏了什么，抱着篮子跑开了。

林昭站在原地，看着她的背影拐进巷子。巷子尽头是沉钟码头的方向，那里的钟已经三十年没响过了。`
  },
  6: {
    title: '第六章 半枚',
    body: `半枚铜钱是母亲留下的唯一东西。

林昭小时候问过，为什么只有半枚。母亲说，另外半枚在他父亲手里，等两半合上，家就全了。后来母亲死了，父亲从没出现过，那半枚就一直挂在他脖子上，从铜绿的颜色看，是很老的物件，边缘被磨得发亮。

直到这天，他在灯下把它翻过来，才发现断口处不是铜的。

断口泛着一点青白，像被人从里面剖开过。他用指甲刮了刮，刮下一层薄薄的铜皮，底下露出银。

这不是一枚被掰断的铜钱。

这是半枚被包在铜里的银钱——有人特意让它看起来不值钱。

他忽然明白白露那句话：从她卖名字那天起，你就不叫林昭了。

那这半枚东西，到底是谁的？`
  },
  7: {
    title: '第七章 码头',
    body: `沉钟码头在城的最东边，水是黑的，浮着一层油光。

林昭到的时候，渡鸦商队的船刚靠岸。船员们把一只只木箱抬下来，箱子上没有标记，只在角上烙着一只闭眼的图案——和信封上一模一样。

白露也在。她披着斗篷，站在栈桥尽头，像在等谁。

“你跟了我一路。”她说，没有回头。

“你跟了我更久。”林昭走到她旁边，“缄默会给你什么？钱，还是记忆？”

白露终于转身。江水在她身后翻着暗色的光。“他们给我一个机会，让我把欠下的债一笔勾销。林昭，你不知道欠着是什么滋味。你只知道丢了什么，不知道背着什么。”

“你欠他们什么？”

她伸出手，掌心朝上。掌纹深处，有一道很细的旧疤，形状像半枚铜钱。

“你娘替你签的字，落的是我的名。”她说，“现在该你还了。”

远处，那口三十年没响的沉钟，忽然发出了一声闷响。`
  },
  8: {
    title: '第八章 暗号',
    body: `码头守夜的是老周，一条腿跛，眼睛却很尖。

“想出城，得对暗号。”他提着灯，把林昭从头照到脚，“三个短音，一个长音，再来三个短音。”

“谁定的规矩？”

“沉钟定的。”老周咧嘴笑，露出一口黄牙，“钟不响，人不走。”

林昭正要开口，阿绫不知从哪里钻出来，扯了扯他的衣角。“我知道。”女孩小声说，“暗号是三个短音。我听过好多回，他们敲箱盖，就是这个。”

老周的笑僵了一下。

林昭看着女孩，心里一沉。三天前她才说不认识戴灰呢帽的女人，今天却知道商队才用的暗号。一个卖花的孤女，怎么会知道这个？

“你从哪儿听来的？”他压低声。

阿绫低下头，把脸埋进花篮里。“我不能说。”她的声音闷闷的，“说了，花就不香了。”

老周在旁边咳了一声，敲了三下灯杆。远处的船上，有人应了三下。

林昭没有再问。他牵起女孩的手，她的手心全是汗，还有一点花粉的甜味。`
  },
  9: {
    title: '第九章 涂改的名册',
    body: `档案馆的名册摊在桌上，纸页发脆，一翻就掉渣。

一九九八年那一册，第三十七页，原本该有林素的名字，如今只剩一道被刀片刮过的白痕。白痕下面，隐约透出另一行字，被人用力描过许多遍。

林昭凑近灯，一个字一个字地认。

——林昭，男，七岁，殁于冬月十九。

他的手开始抖。这个名字后面，本该跟着他的出生年月，却被人换成了死亡日期。他想起那个荒唐的细节：他确实记不清母亲下葬那天，自己站在哪一边。

因为他不在。或者说，被记在册上的那个他，不在。

“你也看到了。”

沈砚的声音从门口传来。林昭回头——老人仍穿着那件扣到顶的制服，仍坐在值夜的灯下，好像昨晚从没上过那辆车。

“你不是走了吗？”林昭听见自己的声音发紧。

沈砚看着那页名册，脸上没有一点意外。“有些人不走，是走不了的。”他说，“就像有些名字，写上去，就擦不掉了。”

灯芯爆了一下。林昭忽然发现，沈砚的影子落在墙上，比火光多出了一截。`
  },
  10: {
    title: '第十章 通缉',
    body: `通缉的告示天亮前就贴满了南市。

林昭的名字写在最上面，罪名是盗窃国家档案、私贩禁忆。画像画得不像他，眼睛却抓得很准——那种随时准备逃走的神色。

他把帽檐压得更低，从告示下走过。茶摊上有人念：“赏银五百，活捉加倍。”

“五百。”卖花女孩不知什么时候跟了上来，“这么多钱，够我卖十年花。”

“那你去告发我。”林昭说。

阿绫摇头，认真地看着他。“告发你，就没人买我的花了。”

他没有笑。他想起档案馆那页名册上的死亡日期，忽然觉得，也许通缉令上的这个人，才是真正活着的那个。

“跟我走吗？”他问。

“去哪儿？”

“去沉钟。”他说，“去把钟敲响。”`
  },
  11: {
    title: '第十一章 另一半',
    body: `缄默会的人在沉钟底下等了很多年。

林昭被带进去的时候，先看见的是钟。它比想象中大，钟身乌黑，刻满细密的名字，一层压着一层，最底下的已经被磨平了。

白露站在钟下，手里托着另外半枚。

那半枚是银的，断口和他手里的一模一样。两半对上的时候，发出一声很轻的鸣响，像很远的地方有人叹了口气。

“合上了。”白露说，“现在你可以问了。”

“我娘到底卖的是什么？”

“她卖的是你的死。”白露把合拢的银钱按进钟身的一个凹槽里，“一个七岁就该死掉的孩子，从名册上被划掉，又从火里被抱出来。她用自己的记忆换你活下来，代价是——你得替所有被划掉的人，把名字记住。”

钟身亮了一下。那些刻痕里的名字，一个接一个浮出来，密密麻麻，一直延伸到看不见的地方。

林昭忽然听见母亲的声音，很轻，混在钟鸣里：

“昭儿，数清楚。”

他抬起头。`
  },
  12: {
    title: '第十二章 沉钟',
    body: `沉钟响的时候，整座城都听见了。

不是一声，是无数声叠在一起，像有人把三十年的寂静一次还了回来。江水翻涌，码头的灯一盏接一盏地灭，又在更远的地方亮起。

林昭站在钟下，手里握着合拢的银钱。白露已经不见了，缄默会的人也不见了，只剩下钟身上那些名字，还在暗处微微发亮。

他数到第一千个的时候，看见了自己的名字。

不是“林昭”——是七岁那年，被人写进死亡名册的那三个字。字迹很稚嫩，像孩子自己描上去的。

原来他早就在这儿了。在钟里，在这座城最深的记忆里，等了整整二十年。

阿绫在钟外喊他。女孩的声音穿过铜壁，变得很闷：“林老板——你的花，还要不要了？”

林昭笑了一下。

他把银钱放回钟身的凹槽，转身往外走。身后，沉钟仍在响，一声接着一声，像有人在很远的地方，慢慢数着这座城欠下的所有名字。

雨停了。`
  }
};

const memoryChapters = (): Chapter[] =>
  Object.entries(memoryBodies).map(([idx, c]) => {
    const i = Number(idx);
    return {
      id: `ch-m-${i}`,
      worldId: 'w-memory',
      idx: i,
      title: c.title,
      wordCount: words(c.body),
      status: 'imported' as const,
      updatedAt: ago(60 * 24 * 3 + i * 7),
      bodyMd: c.body
    };
  });

const memoryEntities = (): Entity[] => [
  {
    id: 'e-linzhao',
    worldId: 'w-memory',
    kind: 'character',
    name: '林昭',
    aliases: ['阿昭', '昭哥'],
    oneLiner: '靠辨别伪造记忆为生的记忆贩子，尝得出谎。',
    sheet: {
      年龄: '二十七',
      外貌: '瘦高，左小指缺半截，常年戴一顶旧毡帽',
      欲望: '找回七岁那年被抹掉的三个月',
      恐惧: '发现自己也是被造出来的记忆',
      秘密: '他能尝出记忆里的谎言，却尝不出自己的',
      口癖: '「这味道不对。」'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 1,
    updatedAt: ago(90)
  },
  {
    id: 'e-shenyan',
    worldId: 'w-memory',
    kind: 'character',
    name: '沈砚',
    aliases: ['老沈', '沈管理员'],
    oneLiner: '北仓档案馆夜班管理员，扣子永远扣到最上面一颗。',
    sheet: {
      年龄: '五十上下',
      外貌: '头发梳得齐，制服笔挺，指节有旧伤',
      欲望: '守住师父留下的封条',
      恐惧: '名字被人从名册上擦掉',
      秘密: '三年前那晚，他并不在医院',
      状态: '第4章称已离城，第9章仍当值'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 2,
    updatedAt: ago(120)
  },
  {
    id: 'e-bailu',
    worldId: 'w-memory',
    kind: 'character',
    name: '白露',
    aliases: ['露老板'],
    oneLiner: '回声剧场老板，专卖别人活过的黄昏。',
    sheet: {
      年龄: '四十',
      外貌: '墨绿长裙，说话尾音拖长半拍',
      欲望: '勾销母亲替她欠下的债',
      恐惧: '被缄默会当作废档处理',
      秘密: '掌心有半枚铜钱形状的旧疤'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 3,
    updatedAt: ago(200)
  },
  {
    id: 'e-zhouyan',
    worldId: 'w-memory',
    kind: 'character',
    name: '周砚',
    aliases: ['砚哥'],
    oneLiner: '档案室看守（仅第7章出现一次，存疑）。',
    sheet: {
      年龄: '不详',
      外貌: '不详',
      备注: '疑似与「沈砚」重名，置信度 0.61，待人工合并'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 7,
    updatedAt: ago(300)
  },
  {
    id: 'e-laozhou',
    worldId: 'w-memory',
    kind: 'character',
    name: '老周',
    aliases: ['周跛子'],
    oneLiner: '沉钟码头守夜人，跛一条腿，眼睛很尖。',
    sheet: {
      年龄: '六十余',
      外貌: '跛左腿，提一盏旧风灯',
      欲望: '等沉钟再响一次',
      恐惧: '钟响时自己已不在',
      口癖: '「钟不响，人不走。」'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 8,
    updatedAt: ago(340)
  },
  {
    id: 'e-aling',
    worldId: 'w-memory',
    kind: 'character',
    name: '阿绫',
    aliases: ['卖花的'],
    oneLiner: '南市口卖白花的女孩，记得每一张买花的脸。',
    sheet: {
      年龄: '十二三',
      外貌: '总抱一只只装白花的篮子',
      欲望: '把花卖完，攒够钱离开码头',
      恐惧: '说漏嘴之后花就不香了',
      秘密: '知道只有商队才用的三短一长暗号'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 5,
    updatedAt: ago(150)
  },
  {
    id: 'e-city',
    worldId: 'w-memory',
    kind: 'location',
    name: '记忆之城',
    aliases: ['城'],
    oneLiner: '一座靠买卖记忆维持运转的城，记忆税一年一缴。',
    sheet: {
      规则: '记忆可以买卖，但必须登记',
      气候: '常年落雨，青石板路',
      掌权者: '缄默会',
      地标: '沉钟、北仓档案馆、回声剧场'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 1,
    updatedAt: ago(1000)
  },
  {
    id: 'e-archive',
    worldId: 'w-memory',
    kind: 'location',
    name: '北仓档案馆',
    aliases: ['北仓', '档案馆'],
    oneLiner: '城西北的档案馆，地下三层封存着一九九八年前的档案。',
    sheet: {
      位置: '城西北角',
      开放: '仅夜间，三层亮灯',
      禁地: '地下三层，封条「一九九八，勿启」',
      管理员: '沈砚'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 2,
    updatedAt: ago(700)
  },
  {
    id: 'e-theater',
    worldId: 'w-memory',
    kind: 'location',
    name: '回声剧场',
    aliases: ['剧场'],
    oneLiner: '不演戏，只把别人的记忆投在幕布上卖票。',
    sheet: {
      位置: '旧城最热闹的街',
      老板: '白露',
      特色: '幕布上绣着一只闭着的眼',
      规矩: '记忆只放一次，看完即焚'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 3,
    updatedAt: ago(620)
  },
  {
    id: 'e-dock',
    worldId: 'w-memory',
    kind: 'location',
    name: '沉钟码头',
    aliases: ['码头'],
    oneLiner: '城最东边的码头，那口钟已经三十年没响过。',
    sheet: {
      位置: '城最东边，黑水',
      地标: '沉钟',
      守夜人: '老周',
      势力: '渡鸦商队在此卸货'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 7,
    updatedAt: ago(480)
  },
  {
    id: 'e-silent',
    worldId: 'w-memory',
    kind: 'faction',
    name: '缄默会',
    aliases: ['闭眼的人'],
    oneLiner: '掌管记忆封存的秘密组织，印记是一只闭着的眼。',
    sheet: {
      目标: '回收所有未被登记的私人记忆',
      印记: '闭眼',
      据点: '沉钟之下',
      手段: '以债为绳，以名册为账'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 4,
    updatedAt: ago(400)
  },
  {
    id: 'e-raven',
    worldId: 'w-memory',
    kind: 'faction',
    name: '渡鸦商队',
    aliases: ['渡鸦'],
    oneLiner: '沿黑水往来的商队，木箱角上烙着闭眼图案。',
    sheet: {
      业务: '名义上贩运干货，实则替缄默会运「货」',
      据点: '沉钟码头',
      标志: '木箱角的闭眼烙印'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 7,
    updatedAt: ago(380)
  },
  {
    id: 'e-coin',
    worldId: 'w-memory',
    kind: 'item',
    name: '半枚铜钱',
    aliases: ['铜钱', '银钱'],
    oneLiner: '母亲留下的半枚旧钱，断口处藏着银。',
    sheet: {
      来历: '母亲林素留下的唯一遗物',
      外观: '外裹铜皮，断口露出银',
      另一半: '在缄默会手中',
      作用: '合拢后可开启沉钟'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 6,
    updatedAt: ago(260)
  },
  {
    id: 'e-tax',
    worldId: 'w-memory',
    kind: 'concept',
    name: '记忆税',
    aliases: ['税'],
    oneLiner: '城里按年征收的记忆税，缴不起的人要交出某一年。',
    sheet: {
      周期: '一年一缴',
      形式: '以记忆抵税，按年份计价',
      豁免: '缄默会成员',
      真相: '用于供养沉钟与整座城的记忆库'
    },
    origin: 'imported',
    status: 'active',
    firstAppearanceChapter: 1,
    updatedAt: ago(900)
  },
  {
    id: 'e-blank',
    worldId: 'w-memory',
    kind: 'concept',
    name: '空白档案',
    aliases: ['空档'],
    oneLiner: '被抹去姓名与死期的档案，只留下一道刀刮的白痕。',
    sheet: {
      特征: '姓名与日期被刀片刮除',
      用途: '让一个「该死的人」从记录里消失',
      关联: '林昭七岁那年的死亡登记'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 9,
    updatedAt: ago(210)
  }
];

const memoryFacts = (): Fact[] => [
  f('f1', 'e-linzhao', '林昭', '年龄', '二十七', 'canon', 1, 1, null, true),
  f('f2', 'e-linzhao', '林昭', '职业', '记忆贩子', 'canon', 1, 1, null, true),
  f('f3', 'e-linzhao', '林昭', '位置', '北仓档案馆', 'derived', 2, 2, 6, false),
  f('f4', 'e-linzhao', '林昭', '位置', '回声剧场', 'derived', 3, 7, null, false),
  f('f5', 'e-linzhao', '林昭', '持有', '半枚铜钱', 'derived', 6, 6, null, false),
  f('f6', 'e-linzhao', '林昭', '妹妹', '林晚（存疑）', 'rumor', 5, 5, null, false),
  f('f7', 'e-linzhao', '林昭', '状态', '被通缉', 'derived', 10, 10, null, false),
  f('f8', 'e-shenyan', '沈砚', '身份', '北仓档案馆夜班管理员', 'canon', 2, 2, null, true),
  f('f9', 'e-shenyan', '沈砚', '与林昭', '旧识', 'derived', 4, 4, null, false),
  f('f10', 'e-shenyan', '沈砚', '知晓', '七岁档案被涂改', 'derived', 9, 9, null, false),
  f('f11', 'e-bailu', '白露', '身份', '回声剧场老板', 'canon', 3, 3, null, true),
  f('f12', 'e-bailu', '白露', '与林昭', '交易对象', 'derived', 7, 7, null, false),
  f('f13', 'e-silent', '缄默会', '目的', '回收所有私人记忆', 'canon', 4, 4, null, true),
  f('f14', 'e-silent', '缄默会', '成员', '沈砚（存疑）', 'rumor', 10, 10, null, false),
  f('f15', 'e-city', '记忆之城', '规则', '记忆可买卖', 'canon', 1, 1, null, true),
  f('f16', 'e-city', '记忆之城', '规则', '记忆税按年征收', 'canon', 1, 1, null, true),
  f('f17', 'e-coin', '半枚铜钱', '来历', '母亲遗物', 'derived', 6, 6, null, false),
  f('f18', 'e-coin', '半枚铜钱', '另一半', '在缄默会手中', 'rumor', 11, 11, null, false),
  f('f19', 'e-aling', '阿绫', '身份', '南市口卖花女孩', 'derived', 5, 5, null, false),
  f('f20', 'e-aling', '阿绫', '知晓', '沉钟码头暗号', 'derived', 8, 8, null, false),
  f('f21', 'e-laozhou', '老周', '身份', '沉钟码头守夜人', 'canon', 8, 8, null, true),
  f('f22', 'e-blank', '空白档案', '关联', '林昭七岁死亡登记', 'derived', 9, 9, null, false),
  f('f23', 'e-linzhao', '林昭', '年龄', '二十', 'derived', 3, 3, 5, false)
];

function f(
  id: string,
  subjectId: string,
  subjectName: string,
  predicate: string,
  objectText: string,
  factType: Fact['factType'],
  sourceChapter: number,
  validFromChapter: number,
  validUntilChapter: number | null,
  locked: boolean
): Fact {
  return {
    id,
    worldId: 'w-memory',
    subjectId,
    subjectName,
    predicate,
    objectText,
    factType,
    confidence: factType === 'canon' ? 1 : factType === 'rumor' ? 0.42 : 0.86,
    origin: factType === 'canon' ? 'imported' : 'derived',
    sourceChapter,
    validFromChapter,
    validUntilChapter,
    locked
  };
}

const memoryHooks = (): Hook[] => [
  {
    id: 'h1',
    worldId: 'w-memory',
    kind: '道具',
    title: '铜钱的另一半',
    status: 'open',
    startChapter: 6,
    lastAdvancedChapter: 9,
    expectedPayoff: '终章由白露交出，两半合拢开启沉钟',
    notes: '第 11 章已合拢，回收中'
  },
  {
    id: 'h2',
    worldId: 'w-memory',
    kind: '身份之谜',
    title: '七岁那三个月的空白',
    status: 'progressing',
    startChapter: 1,
    lastAdvancedChapter: 11,
    expectedPayoff: '揭示林昭被登记为死亡、又被母亲用记忆换回',
    notes: '第 9 章名册涂改是关键证据'
  },
  {
    id: 'h3',
    worldId: 'w-memory',
    kind: '身份之谜',
    title: '沈砚的缄默会身份',
    status: 'open',
    startChapter: 4,
    lastAdvancedChapter: 3,
    expectedPayoff: '沈砚承认三年前调档的人是自己',
    notes: '已连续多章未推进，需尽快处理'
  },
  {
    id: 'h4',
    worldId: 'w-memory',
    kind: '感情线',
    title: '阿绫的花与那句死讯',
    status: 'deferred',
    startChapter: 5,
    lastAdvancedChapter: 5,
    expectedPayoff: '阿绫说出「你娘让你别去码头」的来历',
    notes: '作者主动推迟，等沉钟线收束后再接'
  },
  {
    id: 'h5',
    worldId: 'w-memory',
    kind: '地点',
    title: '回声剧场的第三排座',
    status: 'progressing',
    startChapter: 3,
    lastAdvancedChapter: 10,
    expectedPayoff: '第三排永远空着，坐的是被抹掉名字的人',
    notes: '幕布上的闭眼与缄默会同源'
  },
  {
    id: 'h6',
    worldId: 'w-memory',
    kind: '谜题',
    title: '林晚是否真实存在',
    status: 'open',
    startChapter: 5,
    lastAdvancedChapter: 7,
    expectedPayoff: '确认林昭是否真有一个妹妹，或只是伪造记忆',
    notes: '仅一条 rumor 级事实支撑'
  },
  {
    id: 'h7',
    worldId: 'w-memory',
    kind: '世界规则',
    title: '记忆税的真正用途',
    status: 'resolved',
    startChapter: 1,
    lastAdvancedChapter: 8,
    expectedPayoff: '第 8 章揭示记忆税用于供养沉钟与城市记忆库',
    notes: '已于第 8 章回收'
  }
];

const memoryRelations = (): Relation[] => [
  r('r1', 'e-linzhao', 'e-shenyan', '旧识', '旧识 · 互相试探', 0.7, 4),
  r('r2', 'e-shenyan', 'e-silent', '效忠', '暗中效忠', 0.5, 4),
  r('r3', 'e-linzhao', 'e-bailu', '交易', '交易对象', 0.6, 7),
  r('r4', 'e-bailu', 'e-silent', '债务', '欠债', 0.45, 7),
  r('r5', 'e-linzhao', 'e-aling', '照拂', '照拂', 0.55, 5),
  r('r6', 'e-laozhou', 'e-linzhao', '监视', '监视', 0.3, 8),
  r('r7', 'e-silent', 'e-city', '掌控', '暗中掌控', 0.85, 4),
  r('r8', 'e-bailu', 'e-theater', '经营', '经营', 0.6, 3),
  r('r9', 'e-linzhao', 'e-coin', '持有', '持有', 0.9, 6),
  r('r10', 'e-aling', 'e-dock', '熟悉', '熟悉', 0.4, 8),
  r('r11', 'e-zhouyan', 'e-shenyan', '疑似同一人', '疑似重名', 0.61, 7)
];

function r(
  id: string,
  srcId: string,
  dstId: string,
  kind: string,
  label: string,
  strength: number,
  sinceChapter: number
): Relation {
  return {
    id,
    worldId: 'w-memory',
    srcId,
    dstId,
    kind,
    label,
    strength,
    sinceChapter,
    untilChapter: null,
    note: ''
  };
}

const memoryIssues = (): Issue[] => [
  {
    id: 'i1',
    worldId: 'w-memory',
    chapterId: 'ch-m-3',
    chapterIdx: 3,
    type: '事实冲突',
    severity: 'blocker',
    confidence: 0.94,
    evidence: [
      {
        chapterIdx: 3,
        lineStart: 12,
        lineEnd: 12,
        quote: '白露问他多大，他说自己刚满二十。'
      },
      {
        chapterIdx: 1,
        lineStart: 5,
        lineEnd: 5,
        quote: '林昭把伞压低，穿过南市的灯影。'
      }
    ],
    conflictingFactIds: ['f1', 'f23'],
    explanation:
      '设定与正文对林昭年龄的记载不一致：正典为二十七，第 3 章正文却称他「刚满二十」。第 3 章随后又借白露之口说「今年该二十七了」，同一章内亦自相矛盾。',
    suggestedFix: '将第 3 章「刚满二十」改为「二十七」，或把该句解释为林昭对外谎报年龄。',
    code: 'temporal.age_mismatch',
    status: 'open',
    createdAt: ago(180)
  },
  {
    id: 'i2',
    worldId: 'w-memory',
    chapterId: 'ch-m-9',
    chapterIdx: 9,
    type: '存在性冲突',
    severity: 'blocker',
    confidence: 0.88,
    evidence: [
      {
        chapterIdx: 4,
        lineStart: 17,
        lineEnd: 18,
        quote: '那天夜里，沈砚在城门口上了车。他说不再回来。'
      },
      {
        chapterIdx: 9,
        lineStart: 9,
        lineEnd: 9,
        quote: '老人仍穿着那件扣到顶的制服，仍坐在值夜的灯下。'
      }
    ],
    conflictingFactIds: [],
    explanation:
      '沈砚在第 4 章已明确离城且声称不再回来，却在第 9 章毫无过渡地重新出现在档案馆值夜。若为刻意伏笔，正文缺少任何暗示。',
    suggestedFix: '在第 9 章补一句「他没有走成」的缘由，或把第 4 章改为「说不再回来」的转述。',
    code: 'existence.character_reentry',
    status: 'open',
    createdAt: ago(170)
  },
  {
    id: 'i3',
    worldId: 'w-memory',
    chapterId: 'ch-m-11',
    chapterIdx: 11,
    type: '事实冲突',
    severity: 'major',
    confidence: 0.76,
    evidence: [
      {
        chapterIdx: 6,
        lineStart: 3,
        lineEnd: 4,
        quote: '从铜绿的颜色看，是很老的物件。'
      },
      {
        chapterIdx: 11,
        lineStart: 5,
        lineEnd: 5,
        quote: '那半枚是银的，断口和他手里的一模一样。'
      }
    ],
    conflictingFactIds: ['f17'],
    explanation:
      '第 6 章半枚铜钱外表为铜绿，第 11 章另一半却直接写成银质。第 6 章虽有「铜皮裹银」的暗示，但两章的材质描述口径需统一。',
    suggestedFix: '在第 6 章提前点明「铜皮下泛银」，与第 11 章呼应。',
    code: 'physical.material_drift',
    status: 'open',
    createdAt: ago(160)
  },
  {
    id: 'i4',
    worldId: 'w-memory',
    chapterId: 'ch-m-8',
    chapterIdx: 8,
    type: '知识越界',
    severity: 'major',
    confidence: 0.71,
    evidence: [
      {
        chapterIdx: 8,
        lineStart: 6,
        lineEnd: 7,
        quote: '阿绫不知从哪里钻出来，扯了扯他的衣角。「我知道。」'
      },
      {
        chapterIdx: 5,
        lineStart: 6,
        lineEnd: 6,
        quote: '阿绫想了想，摇头。「我什么都不知道。」'
      }
    ],
    conflictingFactIds: ['f20'],
    explanation:
      '阿绫在第 5 章明确表示不认识相关人物，第 8 章却熟知只有渡鸦商队使用的暗号。她如何获得这一知识，正文未交代。',
    suggestedFix: '在第 5 章埋一句她常在码头过夜的细节，或在本章让她承认「听箱子听的」。',
    code: 'knowledge.boundary',
    status: 'open',
    createdAt: ago(150)
  },
  {
    id: 'i5',
    worldId: 'w-memory',
    chapterId: 'ch-m-10',
    chapterIdx: 10,
    type: '文风疲劳',
    severity: 'minor',
    confidence: 0.99,
    evidence: [
      {
        chapterIdx: 10,
        lineStart: 2,
        lineEnd: 2,
        quote: '林昭笑了一下，那笑没有到眼睛里。'
      }
    ],
    conflictingFactIds: [],
    explanation: '「笑了一下 / 那笑没到眼睛里」句式全书出现 7 次，第 10 章单章出现 3 次，读感重复。',
    suggestedFix: '保留 2 处，其余改写为动作或环境描写。',
    code: 'style.fatigue_phrase',
    status: 'open',
    createdAt: ago(140)
  },
  {
    id: 'i6',
    worldId: 'w-memory',
    chapterId: 'ch-m-12',
    chapterIdx: 12,
    type: '章末同构',
    severity: 'minor',
    confidence: 0.82,
    evidence: [
      { chapterIdx: 10, lineStart: 14, lineEnd: 14, quote: '「去沉钟。」他说，「去把钟敲响。」' },
      { chapterIdx: 11, lineStart: 20, lineEnd: 20, quote: '他抬起头。' },
      { chapterIdx: 12, lineStart: 22, lineEnd: 22, quote: '雨停了。' }
    ],
    conflictingFactIds: [],
    explanation: '第 10–12 章连续以极短句收尾，长度分布高度相似，形成机械的「金句结尾」节奏。',
    suggestedFix: '第 11 章改为落在动作或对话上，打散节奏。',
    code: 'style.chapter_ending',
    status: 'open',
    createdAt: ago(130)
  },
  {
    id: 'i7',
    worldId: 'w-memory',
    chapterId: 'ch-m-7',
    chapterIdx: 7,
    type: '关系突变',
    severity: 'pending',
    confidence: 0.44,
    evidence: [
      {
        chapterIdx: 7,
        lineStart: 13,
        lineEnd: 14,
        quote: '她伸出手，掌心朝上……「现在该你还了。」'
      }
    ],
    conflictingFactIds: ['f12'],
    explanation:
      '白露从「交易对象」骤然转为向林昭追债，情感与利益立场的转变缺少铺垫。证据仅一条，不足以确认是矛盾还是刻意反转。',
    suggestedFix: '若为反转，在第 3 章补一处她对旧疤的遮掩。',
    code: 'relation.abrupt_shift',
    status: 'open',
    createdAt: ago(120)
  },
  {
    id: 'i8',
    worldId: 'w-memory',
    chapterId: 'ch-m-8',
    chapterIdx: 8,
    type: '规则违反',
    severity: 'major',
    confidence: 0.65,
    evidence: [
      {
        chapterIdx: 1,
        lineStart: 8,
        lineEnd: 8,
        quote: '记忆税一年一缴，缴不起的人要交出某一年。'
      },
      {
        chapterIdx: 8,
        lineStart: 16,
        lineEnd: 16,
        quote: '老周说，这个月的税，码头替他垫了。'
      }
    ],
    conflictingFactIds: ['f16'],
    explanation: '记忆税设定为一年一缴，第 8 章却按月提及「这个月的税」。',
    suggestedFix: '改为「今年的税」，或补一条码头代缴的例外规则。',
    code: 'rule.tax_period',
    status: 'resolved',
    createdAt: ago(240)
  }
];

/* ------------------------------------------------------------------ */
/* 灰烬与渡鸦 · 从零孵化 3 章                                          */
/* ------------------------------------------------------------------ */

const ashBodies: { idx: number; title: string; body: string; status: Chapter['status'] }[] = [
  {
    idx: 1,
    title: '第一章 灰港',
    status: 'final',
    body: `灰港的早晨没有太阳，只有一层悬在桅杆上的白。

渡鸦靠在码头的缆桩上，等一艘迟到了三天的船。他替人送信，从不问信里写了什么，只问收信人还在不在。这行当干了十一年，他见过太多收信人已经变成墓碑上的名字。

船来的时候，甲板上只下来一个人。

那是个铸钟人的女儿，叫苏弥。她抱着一只裹得严严实实的木匣，匣子里有金属相碰的轻响。

“你是渡鸦？”她问。

“看信。”他伸出手。

“没有信。”苏弥把木匣抱得更紧，“我爹死了。他临死前说，把这口钟送到灰港，找一个叫渡鸦的人，然后——把钟敲响。”

渡鸦收回手。他抬头看了看天，白得没有一点缝隙。

“这城里的人，三十年没听过钟声了。”他说。`
  },
  {
    idx: 2,
    title: '第二章 铜钟',
    status: 'final',
    body: `木匣打开的时侯，渡鸦闻到一股很淡的腥甜。

钟不大，一尺来高，通体乌黑，钟身上没有纹样，只在钟口内侧刻着一行很小的字。他用指腹一点点摸过去，摸出七个字：

——敲响者，代我活。

“你爹是焚钟教团的人。”渡鸦说。

苏弥没有否认。她坐在门槛上，双手抱着膝盖，声音很轻：“教团说这钟能召回死去的人。我爹信了一辈子，临死才知道是假的。可他还是让我送来。”

“为什么送到我这儿？”

“因为你是唯一一个，从来不看信的人。”她抬起头，“也只有你，不会想知道钟里关着谁。”

渡鸦把钟放回匣子里，盖上盖子。屋外的风穿过灰港的窄巷，像有人在远处试音。`
  },
  {
    idx: 3,
    title: '第三章 未响',
    status: 'generating',
    body: `那天夜里，渡鸦第一次把钟挂上了梁。

他没有敲。他只是坐在钟下，听它不响的样子。苏弥说，钟响一次，就要有一个人替它活下去，他不知道这句话是真是假，也不知道自己凭什么要信。

灰烬是后半夜来的。`
  }
];

const ashChapters = (): Chapter[] =>
  ashBodies.map((c) => ({
    id: `ch-a-${c.idx}`,
    worldId: 'w-ash',
    idx: c.idx,
    title: c.title,
    wordCount: words(c.body),
    status: c.status,
    updatedAt: ago(30 - c.idx * 4),
    bodyMd: c.body
  }));

const ashEntities = (): Entity[] => [
  {
    id: 'e-ravenman',
    worldId: 'w-ash',
    kind: 'character',
    name: '渡鸦',
    aliases: ['信使'],
    oneLiner: '灰港的信使，只问收信人还在不在。',
    sheet: {
      年龄: '三十余',
      外貌: '黑外套，左手常揣在兜里',
      欲望: '送完最后一封信就离开灰港',
      恐惧: '发现自己也是信里要送走的人',
      口癖: '「看信。」'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 1,
    updatedAt: ago(40)
  },
  {
    id: 'e-sumi',
    worldId: 'w-ash',
    kind: 'character',
    name: '苏弥',
    aliases: ['铸钟人的女儿'],
    oneLiner: '铸钟人之女，抱着一口不该被敲响的钟来到灰港。',
    sheet: {
      年龄: '十九',
      外貌: '短发，指腹有铸钟留下的烫疤',
      欲望: '弄清父亲临终那句话的意思',
      恐惧: '钟响之后，死的会是自己',
      秘密: '她其实知道钟里关着谁'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 1,
    updatedAt: ago(35)
  },
  {
    id: 'e-ashgirl',
    worldId: 'w-ash',
    kind: 'character',
    name: '灰烬',
    aliases: ['小女孩'],
    oneLiner: '后半夜出现在钟下的女孩，来历不明。',
    sheet: {
      年龄: '看似十岁',
      外貌: '一身灰，赤脚',
      欲望: '听一次钟响',
      秘密: '名字取自钟里烧剩的灰'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 3,
    updatedAt: ago(20)
  },
  {
    id: 'e-grayport',
    worldId: 'w-ash',
    kind: 'location',
    name: '灰港',
    aliases: ['港'],
    oneLiner: '终年没有太阳的港口，三十年未闻钟声。',
    sheet: {
      气候: '白雾不散，无日出',
      禁忌: '不许敲钟',
      势力: '焚钟教团暗中控制'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 1,
    updatedAt: ago(60)
  },
  {
    id: 'e-cult',
    worldId: 'w-ash',
    kind: 'faction',
    name: '焚钟教团',
    aliases: ['教团'],
    oneLiner: '相信钟声能召回死者的教团，守着灰港的禁忌。',
    sheet: {
      信条: '钟响一次，代人活一次',
      手段: '铸钟、送钟、封声',
      秘密: '教团高层从未真正敲过钟'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 2,
    updatedAt: ago(55)
  },
  {
    id: 'e-bell',
    worldId: 'w-ash',
    kind: 'item',
    name: '无名之钟',
    aliases: ['钟'],
    oneLiner: '一尺高的乌黑小钟，钟口内侧刻着七个字。',
    sheet: {
      来历: '苏弥父亲临终所托',
      铭文: '敲响者，代我活',
      禁忌: '响一次，须有人代它活下去'
    },
    origin: 'derived',
    status: 'active',
    firstAppearanceChapter: 2,
    updatedAt: ago(45)
  }
];

const ashFacts = (): Fact[] => [
  af('af1', 'e-ravenman', '渡鸦', '职业', '灰港信使', 'canon', 1, 1, null, true),
  af('af2', 'e-ravenman', '渡鸦', '位置', '灰港码头', 'derived', 1, 1, null, false),
  af('af3', 'e-sumi', '苏弥', '身份', '铸钟人之女', 'canon', 1, 1, null, true),
  af('af4', 'e-sumi', '苏弥', '持有', '无名之钟', 'derived', 2, 2, null, false),
  af('af5', 'e-grayport', '灰港', '禁忌', '不许敲钟', 'canon', 1, 1, null, true),
  af('af6', 'e-cult', '焚钟教团', '信条', '钟响一次，代人活一次', 'canon', 2, 2, null, true),
  af('af7', 'e-bell', '无名之钟', '铭文', '敲响者，代我活', 'derived', 2, 2, null, false),
  af('af8', 'e-ashgirl', '灰烬', '身份', '来历不明的女孩', 'rumor', 3, 3, null, false)
];

function af(
  id: string,
  subjectId: string,
  subjectName: string,
  predicate: string,
  objectText: string,
  factType: Fact['factType'],
  sourceChapter: number,
  validFromChapter: number,
  validUntilChapter: number | null,
  locked: boolean
): Fact {
  return {
    id,
    worldId: 'w-ash',
    subjectId,
    subjectName,
    predicate,
    objectText,
    factType,
    confidence: factType === 'canon' ? 1 : factType === 'rumor' ? 0.4 : 0.83,
    origin: 'derived',
    sourceChapter,
    validFromChapter,
    validUntilChapter,
    locked
  };
}

const ashHooks = (): Hook[] => [
  {
    id: 'ah1',
    worldId: 'w-ash',
    kind: '道具',
    title: '钟里的七个字',
    status: 'open',
    startChapter: 2,
    lastAdvancedChapter: 2,
    expectedPayoff: '揭示「代我活」的真正代价由谁承担',
    notes: ''
  },
  {
    id: 'ah2',
    worldId: 'w-ash',
    kind: '身份之谜',
    title: '灰烬是谁',
    status: 'progressing',
    startChapter: 3,
    lastAdvancedChapter: 3,
    expectedPayoff: '灰烬是上一任敲钟者留下的灰',
    notes: '第 3 章刚登场'
  },
  {
    id: 'ah3',
    worldId: 'w-ash',
    kind: '世界规则',
    title: '灰港三十年无钟声',
    status: 'open',
    startChapter: 1,
    lastAdvancedChapter: 1,
    expectedPayoff: '教团封锁钟声的真正原因',
    notes: ''
  }
];

const ashRelations = (): Relation[] => [
  ar('ar1', 'e-ravenman', 'e-sumi', '受托', '受托送钟', 0.55, 1),
  ar('ar2', 'e-sumi', 'e-bell', '持有', '持有', 0.8, 2),
  ar('ar3', 'e-ravenman', 'e-bell', '看守', '挂梁', 0.5, 3),
  ar('ar4', 'e-cult', 'e-grayport', '掌控', '暗中掌控', 0.75, 1),
  ar('ar5', 'e-ashgirl', 'e-bell', '聆听', '听钟', 0.35, 3)
];

function ar(
  id: string,
  srcId: string,
  dstId: string,
  kind: string,
  label: string,
  strength: number,
  sinceChapter: number
): Relation {
  return {
    id,
    worldId: 'w-ash',
    srcId,
    dstId,
    kind,
    label,
    strength,
    sinceChapter,
    untilChapter: null,
    note: ''
  };
}

const ashIssues = (): Issue[] => [
  {
    id: 'ai1',
    worldId: 'w-ash',
    chapterId: 'ch-a-3',
    chapterIdx: 3,
    type: '因果断裂',
    severity: 'major',
    confidence: 0.69,
    evidence: [
      {
        chapterIdx: 3,
        lineStart: 5,
        lineEnd: 5,
        quote: '灰烬是后半夜来的。'
      }
    ],
    conflictingFactIds: [],
    explanation: '灰烬的登场没有任何铺垫，前两章未提及任何「后半夜会出现的人」。',
    suggestedFix: '在第 2 章末尾加一句关于夜半叩门声的传闻。',
    code: 'causality.no_foreshadow',
    status: 'open',
    createdAt: ago(25)
  },
  {
    id: 'ai2',
    worldId: 'w-ash',
    chapterId: 'ch-a-2',
    chapterIdx: 2,
    type: '伏笔超期',
    severity: 'pending',
    confidence: 0.5,
    evidence: [],
    conflictingFactIds: [],
    explanation: '「灰港三十年无钟声」自第 1 章埋设后未再推进，按阈值尚未超期，标记观察。',
    suggestedFix: '若下一章仍不推进，安排一次钟声传闻。',
    code: 'hook.stale_watch',
    status: 'open',
    createdAt: ago(22)
  }
];

/* ------------------------------------------------------------------ */
/* 汇总                                                                */
/* ------------------------------------------------------------------ */

export interface DemoState {
  worlds: World[];
  details: Record<string, WorldDetail>;
  entities: Record<string, Entity[]>;
  facts: Record<string, Fact[]>;
  hooks: Record<string, Hook[]>;
  relations: Record<string, Relation[]>;
  chapters: Record<string, Chapter[]>;
  issues: Record<string, Issue[]>;
  settings: Settings;
  pm: Record<string, PmMessage[]>;
  logs: Record<string, LogLine[]>;
  beats: Record<string, Beat>;
  agents: AgentState[];
  style: Record<string, StyleMetrics>;
  importPreview: ImportPreview;
  importReport: ImportReport;
}

const memoryLogScript: [string, string, number, number][] = [
  ['Showrunner', '选拍 · 第13章「沉钟之后」', 812, 1640],
  ['Actor·林昭', '意图：追查铜钱的另一半', 1240, 2310],
  ['Actor·白露', '意图：切断与缄默会的债', 1105, 2180],
  ['Arbiter', '判定：部分成功 · 代价「暴露行踪」', 640, 980],
  ['Writer', '起草场景 1/3 · 沉钟之下', 2860, 5420],
  ['Writer', '起草场景 2/3 · 白露的账', 3012, 5610],
  ['Writer', '起草场景 3/3 · 第一千个名字', 2741, 5230],
  ['Critic', '评审：节奏偏慢，对话密度 18%', 980, 1870],
  ['Auditor', '事实核查：3 项疑点', 1520, 2760],
  ['Advocate', '驳回 1 项误报', 760, 1420],
  ['Judge', '裁定：major 1 · pending 1', 420, 760],
  ['Archivist', '提交 delta：+7 facts · 2 hooks', 1180, 2310]
];

export function memoryLogSeed(): LogLine[] {
  const start = Date.now() - 1000 * 60 * 42;
  return memoryLogScript.map(([agent, action, tokens, ms], i) => ({
    ts: new Date(start + i * 41_000).toISOString(),
    agent,
    action,
    tokens,
    ms
  }));
}

export function ashLogSeed(): LogLine[] {
  const script: [string, string, number, number, number][] = [
    ['Architect', '生成灰港骨架 · +5 实体 · +1 规则', 2860, 6120, 18],
    ['Casting', '铸造 渡鸦 / 苏弥，设定相互隐瞒', 1420, 2740, 14],
    ['Showrunner', '选拍第 1 章 · 灰港的迟到船', 640, 1180, 10],
    ['Writer', '起草场景 1/2 · 甲板上的木匣', 2210, 4820, 7],
    ['Critic', '评审：对话密度偏低，画面感好', 760, 1530, 4],
    ['Auditor', '事实核查：0 项疑点', 420, 880, 2],
    ['Archivist', '提交 delta：+5 facts · 3 hooks', 980, 2010, 1]
  ];
  return script.map(([agent, action, tokens, ms, min]) => ({
    ts: new Date(Date.now() - min * 60000).toISOString(),
    agent,
    action,
    tokens,
    ms
  }));
}

export const logScript = memoryLogScript;

const agents: AgentState[] = [
  { key: 'producer', name: 'Producer', role: '产品经理 · 对接口', status: 'done', lastOutput: '把「先补设定还是先写」拆成两个选项，等用户拍板。' },
  { key: 'producer_review', name: 'Producer · 终审', role: '协作终审', status: 'done', lastOutput: '终审 approve：方向与 canon 一致，没有为收束矛盾偷偷改设定。' },
  { key: 'architect', name: 'Architect', role: '世界骨架', status: 'done', lastOutput: '补齐「缄默会」的三条隐藏规则，新增沉钟相关的 2 处地点约束。' },
  { key: 'worldsmith', name: 'Worldsmith', role: '设定扩充', status: 'idle', lastOutput: '' },
  { key: 'casting', name: 'Casting', role: '角色铸造', status: 'done', lastOutput: '判断本卷无需新增主要角色；阿绫升为常驻配角。' },
  { key: 'showrunner', name: 'Showrunner', role: '节拍', status: 'done', lastOutput: '第 13 拍聚焦林昭与白露，张力上调至高，回收铜钱线。' },
  { key: 'actor', name: 'Actor ×2', role: '角色意图', status: 'done', lastOutput: '林昭想追问母亲死讯；白露想先切断债务再谈条件。' },
  { key: 'arbiter', name: 'Arbiter', role: '裁决', status: 'done', lastOutput: '规则判定：林昭说服部分成功，代价是暴露行踪。' },
  { key: 'writer', name: 'Writer', role: '叙事', status: 'idle', lastOutput: '' },
  { key: 'critic', name: 'Critic', role: '文笔', status: 'done', lastOutput: '第 12 章结尾稍显重复，建议下一章换落点。' },
  { key: 'auditor', name: 'Auditor', role: '事实', status: 'done', lastOutput: '检出 3 项：沈砚位置、铜钱材质、阿绫知识边界。' },
  { key: 'advocate', name: 'Advocate', role: '辩护', status: 'done', lastOutput: '驳回 1 项误报：沈砚重返档案馆可解释为「没有走成」。' },
  { key: 'judge', name: 'Judge', role: '定案', status: 'done', lastOutput: '裁定 major 1、pending 1；blocker 2 转人工。' },
  { key: 'archivist', name: 'Archivist', role: '归档', status: 'done', lastOutput: '第 12 章 delta 已提交，新增事实 6 条，hook 状态更新 2 条。' }
];

export function createDemoState(): DemoState {
  const memoryCh = memoryChapters();
  const ashCh = ashChapters();
  const memoryEntityCount = memoryEntities().length;
  const ashEntityCount = ashEntities().length;

  const worlds: World[] = [
    {
      id: 'w-memory',
      title: '记忆之城',
      premise:
        '一座靠出售记忆维持运转的城市，记忆贩子林昭意外买到了自己七岁那年的死讯。',
      genre: '悬疑 · 奇幻',
      tags: ['悬疑', '奇幻', '记忆', '群像'],
      tone: '冷峻克制',
      entryMode: 'import',
      createdAt: ago(60 * 24 * 26),
      updatedAt: ago(42),
      chapterCount: memoryCh.length,
      entityCount: memoryEntityCount,
      openIssueCount: memoryIssues().filter((i) => i.status === 'open').length
    },
    {
      id: 'w-ash',
      title: '灰烬与渡鸦',
      premise: '灰港三十年没有钟声，一个信使受托送一口不该被敲响的钟。',
      genre: '黑暗奇幻',
      tags: ['黑暗奇幻', '悬疑', '宗教'],
      tone: '低饱和 · 潮湿',
      entryMode: 'scratch',
      createdAt: ago(60 * 24 * 4),
      updatedAt: ago(18),
      chapterCount: ashCh.length,
      entityCount: ashEntityCount,
      openIssueCount: ashIssues().filter((i) => i.status === 'open').length
    }
  ];

  const details: Record<string, WorldDetail> = {
    'w-memory': {
      ...worlds[0],
      canonRules:
        '记忆可买卖但须登记；记忆税一年一缴；缄默会不得直接取走已登记的记忆；沉钟三十年未响。',
      styleSample:
        '雨落在记忆之城的青石板上，声音像有人在很远的地方数钱。',
      stats: {
        entities: memoryEntityCount,
        facts: memoryFacts().length,
        hooks: memoryHooks().length,
        chapters: memoryCh.length,
        issues: memoryIssues().filter((i) => i.status === 'open').length,
        words: memoryCh.reduce((s, c) => s + c.wordCount, 0),
        costCny: 3.42
      }
    },
    'w-ash': {
      ...worlds[1],
      canonRules: '灰港不许敲钟；钟响一次须有人代它活下去；教团高层从未真正敲过钟。',
      styleSample: '灰港的早晨没有太阳，只有一层悬在桅杆上的白。',
      stats: {
        entities: ashEntityCount,
        facts: ashFacts().length,
        hooks: ashHooks().length,
        chapters: ashCh.length,
        issues: ashIssues().filter((i) => i.status === 'open').length,
        words: ashCh.reduce((s, c) => s + c.wordCount, 0),
        costCny: 0.86
      }
    }
  };

  return {
    worlds,
    details,
    entities: { 'w-memory': memoryEntities(), 'w-ash': ashEntities() },
    facts: { 'w-memory': memoryFacts(), 'w-ash': ashFacts() },
    hooks: { 'w-memory': memoryHooks(), 'w-ash': ashHooks() },
    relations: { 'w-memory': memoryRelations(), 'w-ash': ashRelations() },
    chapters: { 'w-memory': memoryCh, 'w-ash': ashCh },
    issues: { 'w-memory': memoryIssues(), 'w-ash': ashIssues() },
    settings: {
      provider: {
        provider: 'mock',
        baseUrl: 'http://127.0.0.1:11434/v1',
        apiKey: '',
        model: 'worldloom-mock-1'
      },
      generation: {
        chapterWords: 1200,
        temperature: 0.82,
        autonomy: 'semi',
        rewriteLimit: 2,
        showThinking: true,
        producerAuto: true,
        producerReview: true
      },
      audit: {
        bias: 'strict',
        hookOverdueThreshold: 8
      },
      import: {
        maxOutputTokens: 8192,
        batchChapters: 3,
        maxSettingsChars: 60000,
        maxFiles: 200,
        maxFileMb: 32,
        maxSplitFiles: 8,
        showThinking: true,
        thinking: 'medium'
      },
      limits: {
        agentMaxTokens: 8192,
        producerMaxTokens: 4096,
        maxRepairs: 2,
        truncationMaxTokens: 16384,
        maxChaptersPerRun: 5,
        maxEntitiesPerExpand: 6,
        maxSuggestions: 4,
        contextRecentChapters: 3,
        contextSettingsChars: 8000,
        contextMemoryChars: 5000,
        contextSearchHits: 16,
        contextEntities: 14,
        contextHooks: 8,
        requestTimeoutSecs: 300,
        requestRetries: 2
      },
      agents: {
        producer: { thinking: 'medium', systemPrompt: '' },
        producer_review: { thinking: 'medium', systemPrompt: '' },
        architect: { thinking: 'medium', systemPrompt: '' },
        worldsmith: { thinking: 'high', systemPrompt: '' },
        casting: { thinking: 'low', systemPrompt: '' },
        showrunner: { thinking: 'medium', systemPrompt: '' },
        actor: { thinking: 'off', systemPrompt: '' },
        arbiter: { thinking: 'medium', systemPrompt: '' },
        writer: { thinking: 'off', systemPrompt: '' },
        critic: { thinking: 'low', systemPrompt: '' },
        auditor: { thinking: 'high', systemPrompt: '' },
        advocate: { thinking: 'medium', systemPrompt: '' },
        judge: { thinking: 'off', systemPrompt: '' },
        archivist: { thinking: 'off', systemPrompt: '' },
        import_extract: { thinking: 'off', systemPrompt: '' },
        reconcile: { thinking: 'medium', systemPrompt: '' }
      }
    },
    pm: {},
    logs: { 'w-memory': memoryLogSeed(), 'w-ash': ashLogSeed() },
    beats: {
      'w-memory': {
        idx: 13,
        goal: '林昭在沉钟下逼白露交出另一半银钱，白露提出以「替他母亲还债」为条件。',
        tension: '高',
        focus: ['林昭', '白露'],
        note: '本章须回应悬置点：铜钱另一半；结尾留一处新裂缝。'
      },
      'w-ash': {
        idx: 3,
        goal: '渡鸦第一次把钟挂上梁，灰烬在夜半出现，要求听一次钟响。',
        tension: '中',
        focus: ['渡鸦', '灰烬'],
        note: '不敲钟也要让钟「几乎」响一次。'
      }
    },
    agents,
    style: {
      'w-memory': {
        baselineLabel: '第 1–8 章基线',
        currentLabel: '第 9–12 章',
        metrics: [
          { key: 'sentence', label: '平均句长', baseline: 21, current: 27, unit: '字' },
          { key: 'dialogue', label: '对话占比', baseline: 34, current: 22, unit: '%' },
          { key: 'metaphor', label: '比喻密度', baseline: 1.8, current: 4.2, unit: '/千字' },
          { key: 'ending', label: '章末问句', baseline: 8, current: 21, unit: '%' }
        ],
        drift: [
          { label: '句子变长，叙述压过对白', note: '第 9 章起平均句长 +6 字，对话密度下降 12 个百分点。', level: 'drift' },
          { label: '比喻使用明显加密', note: '比喻密度翻倍，密集处集中在第 11 章。', level: 'alert' },
          { label: '章末习惯性收短句', note: '连续三章以两字短句结尾。', level: 'drift' },
          { label: '标点与用字保持稳定', note: '逗号句号比例无显著变化。', level: 'stable' }
        ]
      },
      'w-ash': {
        baselineLabel: '第 1–2 章基线',
        currentLabel: '第 3 章',
        metrics: [
          { key: 'sentence', label: '平均句长', baseline: 19, current: 20, unit: '字' },
          { key: 'dialogue', label: '对话占比', baseline: 28, current: 26, unit: '%' },
          { key: 'metaphor', label: '比喻密度', baseline: 2.4, current: 2.6, unit: '/千字' },
          { key: 'ending', label: '章末问句', baseline: 0, current: 0, unit: '%' }
        ],
        drift: [{ label: '文风稳定', note: '与基线差异在阈值内。', level: 'stable' }]
      }
    },
    importPreview: {
      path: '记忆之城_全本.txt',
      filename: '记忆之城_全本.txt',
      format: 'TXT',
      encoding: 'UTF-8',
      wordCount: 98420,
      warnings: ['「序」过短（412 字），已与下一章合并'],
      chapters: memoryCh.map((c, i) => ({
        idx: i + 1,
        title: c.title,
        wordCount: 7200 + ((i * 977) % 2600)
      }))
    },
    importReport: {
      entityStats: [
        { kind: 'character', label: '角色', count: 14, added: 11 },
        { kind: 'location', label: '地点', count: 6, added: 5 },
        { kind: 'faction', label: '势力', count: 3, added: 2 },
        { kind: 'item', label: '物品', count: 4, added: 3 },
        { kind: 'concept', label: '概念', count: 3, added: 2 }
      ],
      conflicts: [
        {
          id: 'ic1',
          entityName: '林昭',
          field: '年龄',
          settingText: '二十七岁，成年已久',
          manuscriptText: '「他说自己刚满二十。」',
          chapterIdx: 3,
          lineStart: 12,
          lineEnd: 12,
          quote: '白露问他多大，他说自己刚满二十。'
        },
        {
          id: 'ic2',
          entityName: '半枚铜钱',
          field: '材质',
          settingText: '铜质，外有铜绿',
          manuscriptText: '「那半枚是银的。」',
          chapterIdx: 11,
          lineStart: 5,
          lineEnd: 5,
          quote: '那半枚是银的，断口和他手里的一模一样。'
        },
        {
          id: 'ic3',
          entityName: '记忆税',
          field: '征收周期',
          settingText: '一年一缴',
          manuscriptText: '「这个月的税，码头替他垫了。」',
          chapterIdx: 8,
          lineStart: 16,
          lineEnd: 16,
          quote: '老周说，这个月的税，码头替他垫了。'
        }
      ],
      duplicates: [
        {
          id: 'id1',
          primary: { name: '沈砚', aliases: ['老沈'], chapter: 2 },
          secondary: { name: '周砚', aliases: ['砚哥'], chapter: 7 },
          confidence: 0.61
        },
        {
          id: 'id2',
          primary: { name: '林昭', aliases: ['阿昭'], chapter: 1 },
          secondary: { name: '昭哥', aliases: [], chapter: 10 },
          confidence: 0.93
        }
      ],
      factsAdded: 23,
      hooksFound: 7,
      costCny: 0.94
    }
  };
}
