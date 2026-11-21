# An enum built the long way: a constructor taking more than the name and ordinal,
# one handing on to the other with this(...), the array filled slot by slot, and
# that array read again after it is stored.
.class public final enum Lt/smali/Shade;
.super Ljava/lang/Enum;

.field public static final enum DARK:Lt/smali/Shade;
.field public static final enum LIGHT:Lt/smali/Shade;
.field public static final enum NONE:Lt/smali/Shade;
.field private static final synthetic $VALUES:[Lt/smali/Shade;
.field public static COUNT:I
.field private final tag:Ljava/lang/String;
.field private weight:I

.method static constructor <clinit>()V
    .registers 6
    new-instance v0, Lt/smali/Shade;
    const-string v1, "DARK"
    const/4 v2, 0
    const-string v3, "d"
    const/16 v4, 300
    invoke-direct {v0, v1, v2, v3, v4}, Lt/smali/Shade;-><init>(Ljava/lang/String;ILjava/lang/String;I)V
    sput-object v0, Lt/smali/Shade;->DARK:Lt/smali/Shade;
    new-instance v0, Lt/smali/Shade;
    const-string v1, "LIGHT"
    const/4 v2, 1
    const-string v3, "l"
    invoke-direct {v0, v1, v2, v3}, Lt/smali/Shade;-><init>(Ljava/lang/String;ILjava/lang/String;)V
    sput-object v0, Lt/smali/Shade;->LIGHT:Lt/smali/Shade;
    new-instance v0, Lt/smali/Shade;
    const-string v1, "NONE"
    const/4 v2, 2
    const/4 v3, 0
    invoke-direct {v0, v1, v2, v3}, Lt/smali/Shade;-><init>(Ljava/lang/String;ILjava/lang/String;)V
    sput-object v0, Lt/smali/Shade;->NONE:Lt/smali/Shade;
    const/4 v0, 3
    new-array v0, v0, [Lt/smali/Shade;
    sget-object v1, Lt/smali/Shade;->DARK:Lt/smali/Shade;
    const/4 v2, 0
    aput-object v1, v0, v2
    sget-object v1, Lt/smali/Shade;->LIGHT:Lt/smali/Shade;
    const/4 v2, 1
    aput-object v1, v0, v2
    sget-object v1, Lt/smali/Shade;->NONE:Lt/smali/Shade;
    const/4 v2, 2
    aput-object v1, v0, v2
    sput-object v0, Lt/smali/Shade;->$VALUES:[Lt/smali/Shade;
    sget-object v0, Lt/smali/Shade;->$VALUES:[Lt/smali/Shade;
    array-length v0, v0
    sput v0, Lt/smali/Shade;->COUNT:I
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;ILjava/lang/String;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    iput-object p3, p0, Lt/smali/Shade;->tag:Ljava/lang/String;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;ILjava/lang/String;I)V
    .registers 5
    invoke-direct {p0, p1, p2, p3}, Lt/smali/Shade;-><init>(Ljava/lang/String;ILjava/lang/String;)V
    iput p4, p0, Lt/smali/Shade;->weight:I
    return-void
.end method

.method public static values()[Lt/smali/Shade;
    .registers 1
    sget-object v0, Lt/smali/Shade;->$VALUES:[Lt/smali/Shade;
    invoke-virtual {v0}, [Lt/smali/Shade;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Shade;
    return-object v0
.end method

.method public static valueOf(Ljava/lang/String;)Lt/smali/Shade;
    .registers 2
    const-class v0, Lt/smali/Shade;
    invoke-static {v0, p0}, Ljava/lang/Enum;->valueOf(Ljava/lang/Class;Ljava/lang/String;)Ljava/lang/Enum;
    move-result-object v0
    check-cast v0, Lt/smali/Shade;
    return-object v0
.end method
